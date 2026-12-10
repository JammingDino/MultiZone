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
// The phone build carries SQLite and rustls (0.24, phone standalone), whose
// build scripts compile C. Without the NDK's clang on PATH, a stand-in that
// writes empty objects lets `cargo check` (which never links) check every line
// of Rust; the APK job in CI compiles the C for real.
const env = { ...process.env };
const ndk = spawnSync("which", [`${target}-clang`]).status === 0 || process.env.CC_aarch64_linux_android;
if (!ndk) {
  const stub = new URL("./android-stub/", import.meta.url).pathname;
  env.CC_aarch64_linux_android = stub + "cc";
  env.CXX_aarch64_linux_android = stub + "cc";
  env.AR_aarch64_linux_android = stub + "ar";
  env.CARGO_TARGET_DIR = "src-tauri/target/android-check";
}
const run = spawnSync(
  "cargo",
  ["check", "--lib", "--target", target, "--manifest-path", "src-tauri/Cargo.toml"],
  { stdio: "inherit", env },
);
process.exit(run.status ?? 1);
