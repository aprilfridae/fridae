# The user's Muse

`fridae_muse.py` is Fridae's line to Meta's assistant Muse, started and spoken to by `app-rs/src/bots/muse.rs`.

`kit/musegadget` is the part it needs of Meta's Muse Gadget SDK (github.com/meta/muse-gadget-sdk, `linux/src/musegadget`, commit
`decedeb`, Apache License 2.0, see `kit/LICENSE`). The files are Meta's, unchanged, but for `executor.py`: Meta's runs shell
commands and moves files for Muse, and Fridae's in its place does nothing. Left out as well: files, voice, video, the command
line and the service files. To take a newer version, copy the same files again, keep `executor.py`, and run
`muse/test_fridae_muse.py`.
