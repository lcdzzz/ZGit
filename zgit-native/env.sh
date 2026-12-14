mkdir -p "$PWD/build/tmp"
export TMPDIR="$PWD/build/tmp" MACOSX_DEPLOYMENT_TARGET=14.0
if [ -x "$PWD/build/cargo/bin/cargo" ]; then
    export CARGO_HOME="$PWD/build/cargo" RUSTUP_HOME="$PWD/build/rustup" PATH="$PWD/build/cargo/bin:$PATH"
fi
