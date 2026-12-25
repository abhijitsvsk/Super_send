import os from "node:os";
import path from "node:path";
import { spawn, type ChildProcess } from "node:child_process";

const repoRoot = path.resolve(import.meta.dirname, "../..");
const exeName = process.platform === "win32" ? "Super Send.exe" : "Super Send";
const appBinary = path.join(repoRoot, "target", "release", exeName);

let tauriDriver: ChildProcess | null = null;

export const config = {
  runner: "local",
  specs: ["./specs/**/*.e2e.ts"],
  maxInstances: 1,
  logLevel: "warn",
  bail: 0,
  waitforTimeout: 15000,
  connectionRetryTimeout: 60000,
  connectionRetryCount: 2,
  framework: "mocha",
  reporters: ["spec"],
  hostname: "127.0.0.1",
  port: 4444,
  capabilities: [
    {
      "tauri:options": {
        application: appBinary,
        args: ["--no-tray"],
      },
    },
  ],
  mochaOpts: {
    ui: "bdd",
    timeout: 90000,
  },
  onPrepare: async () => {
    const driverBin = path.join(os.homedir(), ".cargo", "bin", process.platform === "win32" ? "tauri-driver.exe" : "tauri-driver");
    tauriDriver = spawn(driverBin, [], { stdio: ["ignore", "pipe", "pipe"] });
    await new Promise<void>((resolve) => setTimeout(resolve, 1500));
  },
  onComplete: () => {
    if (tauriDriver) {
      tauriDriver.kill();
      tauriDriver = null;
    }
  },
};
