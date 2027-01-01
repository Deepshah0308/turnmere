# For the scripts here: . tools/env.sh (from the project folder). setup.sh puts the compiler into tools/rust and nowhere else.
T=$PWD/tools/rust
if [ -x "$T/cargo/bin/cargo" ]; then export RUSTUP_HOME="$T/rustup" CARGO_HOME="$T/cargo" PATH="$T/cargo/bin:$T/zig/bin:$PATH"; fi
# libraries to link with, for a computer where the -dev packages cannot be installed
if [ -d "$PWD/tools/lib/x86/pc" ]; then export PKG_CONFIG_PATH="$PWD/tools/lib/x86/pc" RUSTFLAGS="-L $PWD/tools/lib/x86"; fi
export CARGO_BUILD_JOBS=2
