# Whisper runtime

`.github/workflows/whisper-runtime.yml` builds whisper.cpp (Vulkan backend, runtime-loaded
backends, static MSVC runtime) for Windows x64 and publishes `whisper-runtime-x64.zip` and
`SHA256SUMS.txt` as a prerelease (never "Latest").

To build a new runtime, push a tag `whisper-runtime-<n>` (next unused number).
To change the whisper.cpp or Vulkan SDK version, edit the `env` block of the workflow
(tag, commit sha, SDK version, installer SHA-256).
