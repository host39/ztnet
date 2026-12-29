#!/usr/bin/env bash
# Installs the tools used by the hosted Android build into its job-local SDK.
set -euo pipefail

sdk=${ANDROID_HOME:?set ANDROID_HOME}
mkdir -p "$sdk/cmdline-tools"
tools="$sdk/cmdline-tools/latest/bin"
if [[ ! -x "$tools/sdkmanager" ]]; then
  download=$(mktemp -d)
  curl --fail --silent --show-error --location --retry 3 \
    https://dl.google.com/android/repository/commandlinetools-linux-17093898_latest.zip \
    --output "$download/tools.zip"
  printf '%s  %s\n' c71a5ad028f8cd0ed744b0876beb0007f93d082a7ba3e215685bb2b6420da9d3 "$download/tools.zip" | sha256sum --check
  unzip -q "$download/tools.zip" -d "$download"
  mv "$download/cmdline-tools" "$sdk/cmdline-tools/latest"
  unlink "$download/tools.zip"
  rmdir "$download"
fi
(set +o pipefail; yes | timeout 120 "$tools/sdkmanager" --sdk_root="$sdk" --licenses)
"$tools/sdkmanager" --sdk_root="$sdk" --install platform-tools 'platforms;android-29' 'platforms;android-37.0' \
  'build-tools;36.0.0' 'ndk;23.1.7779620'
