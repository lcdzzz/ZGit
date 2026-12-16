# Contributing to ZGit

Start from `master`. Keep each change focused on one task.
The [native app](zgit-native/README.md) contains the code and tests for macOS and Windows.

## Verify your change

On an Apple Silicon Mac, install Xcode and stable Rust. Run these commands from the repository root in a desktop session.

```sh
cd zgit-native
./verify.sh
```

The script checks formatting, runs Clippy, builds the app, verifies the packages and runs the tests.
For Windows, follow the [Windows guide](zgit-native/WINDOWS.md).

## Submit a pull request

Open a pull request against `lcdzzz/ZGit` on `master`.
Describe the change and list the tests and platforms you used.
For a performance change, include measurements before and after the change.
Follow the [security policy](SECURITY.md) for private reports.
