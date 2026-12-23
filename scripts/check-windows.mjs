// Type-check the Rust crate for Windows, on any computer: the app, its program
// and its tests, with every `#[cfg(windows)]` line in and every unix one out.
// What it proves: that code compiles for Windows. What it doesn't: linking, the
// C code (SQLite, BoringSSL), and how anything behaves when it runs there; the
// release's Windows job and its `cargo test` do that.
// Skipped, with a note, when the target isn't installed.
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const target = "x86_64-pc-windows-msvc";
const installed = spawnSync("rustup", ["target", "list", "--installed"], { encoding: "utf8" });
if (installed.status !== 0 || !installed.stdout.split(/\r?\n/).includes(target)) {
  console.log(`check:windows skipped: rustup target ${target} is not installed (rustup target add ${target})`);
  process.exit(0);
}
const env = { ...process.env };
// Without Microsoft's compiler, stand-ins that write empty files satisfy the C
// build scripts, and a few tiny headers give BoringSSL's bindings their types.
// `cargo check` never links, so nothing ever looks inside. In a folder of its
// own, so a real Windows build and this one don't undo each other.
if (process.platform !== "win32") {
  const stub = fileURLToPath(new URL("./c-stub/", import.meta.url));
  env.CC_x86_64_pc_windows_msvc = stub + "cc";
  env.CXX_x86_64_pc_windows_msvc = stub + "cc";
  env.AR_x86_64_pc_windows_msvc = stub + "ar";
  env.RC_x86_64_pc_windows_msvc = stub + "rc";
  env.CMAKE_x86_64_pc_windows_msvc = stub + "cmake";
  env.CMAKE_GENERATOR_x86_64_pc_windows_msvc = "Ninja"; // named only so that Visual Studio isn't looked for
  env.BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_msvc = `-ffreestanding -isystem "${stub}include"`;
  env.CARGO_TARGET_DIR = "src-tauri/target/windows-check";
}
const run = spawnSync(
  "cargo",
  ["check", "--locked", "--lib", "--bins", "--tests", "--target", target, "--manifest-path", "src-tauri/Cargo.toml"],
  { stdio: "inherit", env },
);
if (run.status === 0) {
  console.log("check:windows passed: the Rust compiles for Windows. Not checked here: linking, the C code, and running it.");
}
process.exit(run.status ?? 1);
