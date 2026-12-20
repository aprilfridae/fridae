# Local Supertonic 3 narration

The optional English speech worker uses Node 22, the sherpa-onnx native addon and CPU ONNX Runtime. Preview synthesis needs no Python, MLX, PyTorch, cloud token or GPU. The existing Shorts installer, orchestration and export checks still use the app’s Python tools. The model download is separate from the renderer install.

After installing the updated Shorts renderer, call POST `/api/tts/setup` with `{"engine":"supertonic-3"}`. Poll GET `/api/tts` until `supertonic_install.running` is false. Check `supertonic` for the pack and `supertonic_install.error` for failures. Use POST `/api/tts/speak` with `{"voice":"supertonic-0","text":"Every sound has a shape. Let’s hear yours."}`. Successful responses include base64 WAV, sample_rate, voice and duration. Use the same ID in the explainer's voice parameter. IDs end in 0 through 9. The installed production UI needs a separate approved update before it can select this engine.

To test without a server, from the installed engine folder on Linux or macOS run

```sh
node/bin/node renderer/scripts/supertonic.mjs --install
node/bin/node renderer/scripts/supertonic.mjs script.txt preview.wav supertonic-0
```

On Windows use `node/node.exe`. Installation requires tar with bzip2 support. The 129 MB download is checked against a pinned SHA-256 before extraction. See [model terms](https://huggingface.co/Supertone/supertonic-3/blob/main/LICENSE). After setup the worker makes no network requests. It reads text from a file or JSON lines over stdin and writes 44.1 kHz mono PCM16 WAV. The Rust server keeps one worker warm for two minutes. The 4,000-character limit applies to a request. Pause tags support 200, 500 and 900 milliseconds.

For regression testing, run the promo package tests and the Rust TTS tests. With FRIDAE_KIT pointing to the source checkout containing the installed engine, run `cargo test --manifest-path app-rs/Cargo.toml --no-default-features supertonic_local_preview -- --ignored` to exercise two real voices. A local ASR transcript can catch missing words. It cannot establish perceived naturalness.
