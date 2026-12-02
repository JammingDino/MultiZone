// Compile the Rust crate for Android, the way the release's APK job does.
// A desktop-only module that isn't `#[cfg(desktop)]` compiles everywhere but
// there, and the failed APK job skips the updater step, so the release never
// reaches installs (0.22.0, 0.23.0). Skipped, with a note, when the target
// isn't installed.
import { spawnSync } from "node:child_process";

const target = "aarch64-linux-android";
const installed = spawnSync("rustup", ["target", "list", "--installed"], { encoding: "utf8" });
if (installed.status !== 0 || !installed.stdout.split("\n").includes(target)) {
  console.log(`check:android skipped: rustup target ${target} is not installed`);
  process.exit(0);
}
const run = spawnSync(
  "cargo",
  ["check", "--lib", "--target", target, "--manifest-path", "src-tauri/Cargo.toml"],
  { stdio: "inherit" },
);
process.exit(run.status ?? 1);
