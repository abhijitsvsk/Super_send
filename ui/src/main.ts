import "@fontsource/patrick-hand/400.css";
import "@fontsource/kalam/700.css";
import { mount } from "svelte";
import "./styles/tokens.css";
import "./styles/transitions.css";
import "./styles/doodle.css";
import App from "./App.svelte";
import PreviewShell from "./components/PreviewShell.svelte";
import { isPreviewMode } from "./lib/mockApi";
import { store } from "./lib/store.svelte";

const isEmbed =
  typeof window !== "undefined" &&
  new URLSearchParams(window.location.search).get("embed") === "1";

if (isEmbed) {
  window.addEventListener("message", (ev) => {
    const data = ev.data as { type?: string; value?: unknown } | null;
    if (!data?.type) return;
    if (data.type === "ss-theme") store.toggleTheme();
    if (data.type === "ss-sidebar") store.toggleSidebar();
    if (data.type === "ss-qr") store.pairingOpen = true;
    if (data.type === "ss-settings") store.settingsOpen = true;
    if (data.type === "ss-update") {
      if (store.pendingUpdate) {
        store.pendingUpdate = null;
      } else {
        store.pendingUpdate = {
          peer_id: "laptop-win-demo-001",
          version_name: "1.0.1",
          version_code: 1005,
          size_bytes: 34_200_000,
          blake3_hash: "demo-hash",
          abi: "arm64-v8a",
          file_name: "SuperSend-arm64-v1.0.1.apk",
        };
      }
    }
  });
}

mount(isPreviewMode() && !isEmbed ? PreviewShell : App, {
  target: document.getElementById("app")!,
});
