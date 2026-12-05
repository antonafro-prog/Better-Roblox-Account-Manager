// Copies the release ram-daemon and ram-cli binaries into src-tauri/binaries
// with the target-triple suffix Tauri's externalBin expects. The installer
// then places them next to Mastermind.exe, where the app looks for the daemon.
import { execSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";

const triple = execSync("rustc -vV").toString().match(/host: (\S+)/)?.[1];
if (!triple) throw new Error("couldn't read the Rust host triple from `rustc -vV`");
const ext = process.platform === "win32" ? ".exe" : "";
const out = join("src-tauri", "binaries");
mkdirSync(out, { recursive: true });

for (const name of ["ram-daemon", "ram-cli"]) {
  const src = join("target", "release", name + ext);
  if (!existsSync(src)) throw new Error(`${src} is missing; run \`cargo build --release -p ram-daemon -p ram-cli\` first`);
  const dest = join(out, `${name}-${triple}${ext}`);
  copyFileSync(src, dest);
  console.log(`staged ${dest}`);
}
