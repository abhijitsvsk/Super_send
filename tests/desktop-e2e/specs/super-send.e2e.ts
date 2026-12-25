import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";
import assert from "node:assert/strict";

const repoRoot = path.resolve(import.meta.dirname, "../../..");
const benchName = process.platform === "win32" ? "bench-cli.exe" : "bench-cli";
const benchBin = path.join(repoRoot, "target", "release", benchName);

interface PeerHandle {
  proc: ChildProcessWithoutNullStreams;
  ready: { node_id: string; local_addrs: string[]; ticket: string };
  send: (cmd: Record<string, unknown>) => Promise<Record<string, unknown>>;
  close: () => Promise<void>;
}

async function startTestPeer(tmpDir: string, name: string): Promise<PeerHandle> {
  const proc = spawn(
    benchBin,
    [
      "test-peer",
      "--name",
      name,
      "--data-dir",
      path.join(tmpDir, "data"),
      "--download-dir",
      path.join(tmpDir, "dl"),
    ],
    { stdio: ["pipe", "pipe", "pipe"] },
  );

  const rl = readline.createInterface({ input: proc.stdout });
  const waiters: Array<(obj: Record<string, unknown>) => void> = [];
  let pairedPeerId = "";
  let readyResolve!: (val: PeerHandle["ready"]) => void;
  const readyPromise = new Promise<PeerHandle["ready"]>((res) => (readyResolve = res));

  rl.on("line", (line) => {
    try {
      const obj = JSON.parse(line) as Record<string, unknown>;
      if (obj.ready) {
        readyResolve(obj as unknown as PeerHandle["ready"]);
      } else if (obj.event === "peer_paired" && typeof obj.node_id === "string") {
        pairedPeerId = obj.node_id;
      } else if ("ok" in obj && waiters.length > 0) {
        waiters.shift()!(obj);
      }
    } catch {
      // ignore tracing output lines
    }
  });

  const ready = await readyPromise;
  const send = (cmd: Record<string, unknown>) =>
    new Promise<Record<string, unknown>>((resolve) => {
      waiters.push(resolve);
      const payload = cmd.peer_id === "__PAIRED__" ? { ...cmd, peer_id: pairedPeerId } : cmd;
      proc.stdin.write(`${JSON.stringify(payload)}\n`);
    });

  const close = async () => {
    try {
      await send({ cmd: "shutdown" });
    } catch {
      // ignore
    }
    proc.kill();
  };

  return { proc, ready, send, close };
}

describe("Super Send real desktop E2E (WebView2/WebKitGTK + real Rust core)", () => {
  let tmpDir: string;
  let peer: PeerHandle;

  before(async () => {
    tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "supersend-e2e-"));
    peer = await startTestPeer(tmpDir, "Companion Phone");
  });

  after(async () => {
    await peer?.close();
    if (tmpDir) fs.rmSync(tmpDir, { recursive: true, force: true });
  });

  it("boots real Rust engine, pairs with live companion peer, chats, and runs diagnostics", async () => {
    // 1. Wait for engine startup (splash clears). Handle 3-step first-run onboarding on clean profiles.
    const onboardingDialog = await $("[aria-label='First-run setup']");
    const pairBtn = await $("button*=Pair Device");
    await browser.waitUntil(
      async () => (await onboardingDialog.isExisting()) || (await pairBtn.isExisting()),
      { timeout: 20000, timeoutMsg: "Neither onboarding nor Pair Device appeared after splash" },
    );
    if (await onboardingDialog.isExisting()) {
      const nameInput = await $("input[aria-label='Setup device name']");
      await nameInput.waitForExist({ timeout: 5000 });
      await (await $("button*=Next")).click();
      await (await $("h2*=Choose save folder")).waitForExist({ timeout: 5000 });
      await (await $("button*=Next")).click();
      await (await $("h2*=Pair your first device")).waitForExist({ timeout: 5000 });
      await (await $("button=Skip")).click();
      await onboardingDialog.waitForExist({ reverse: true, timeout: 5000 });
    }
    await pairBtn.waitForExist({ timeout: 10000 });
    await pairBtn.click();

    // 2. Switch to Scan / Paste Ticket tab and paste the live companion ticket.
    const enterTab = await $("button[role='tab']*=Scan / Paste Ticket");
    await enterTab.click();
    const textarea = await $("textarea[aria-label='Pairing ticket input']");
    await textarea.setValue(peer.ready.ticket);
    const pairNowBtn = await $("button*=Pair Now");
    await pairNowBtn.click();

    // 3. Verify 6-digit SAS pairing card renders and close modal.
    const sasCode = await $(".sas-code");
    await sasCode.waitForExist({ timeout: 15000 });
    const doneBtn = await $("button*=Done");
    await doneBtn.click();

    // 4. Send a real message and verify it reaches the live companion peer over QUIC!
    const composer = await $("textarea[aria-label='Message input']");
    await composer.waitForExist({ timeout: 10000 });
    await composer.setValue("hello from real e2e https://example.com/e2e");
    await browser.keys("Enter");

    let delivered = false;
    const deadline = Date.now() + 10000;
    while (Date.now() < deadline) {
      const resp = await peer.send({ cmd: "list_messages", peer_id: "__PAIRED__" });
      const raw = JSON.stringify(resp);
      if (raw.includes("hello from real e2e")) {
        delivered = true;
        break;
      }
      await browser.pause(400);
    }
    assert.ok(delivered, "message did not arrive on live companion peer over QUIC");

    // 5. Open Device Info and run live Test Connection diagnostic.
    const profileBtn = await $("button.profile-trigger");
    await profileBtn.click();
    const testConnBtn = await $("button*=Test Connection");
    await testConnBtn.waitForExist({ timeout: 10000 });
    await testConnBtn.click();

    const diagCard = await $(".diag-card");
    await diagCard.waitForExist({ timeout: 12000 });
    const diagText = await diagCard.getText();
    assert.match(diagText, /Connected directly/i);
  });
});
