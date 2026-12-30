# Private memory export

Run on each computer that owns notes. This tool has no network calls. It never rewrites source documents, restarts the app or migrates another device.

From a source checkout use `python3 python/rbx.py memory-export --installed --dry-run` for an inventory of the installed app. Remove `--dry-run` to take a snapshot. To check an existing archive, use `python3 python/rbx.py memory-export --installed --verify ID` with the returned archive ID. In the packaged CLI use `fridae-cli --rbx memory-export`. A source build omits `--installed` to use its own app home.

The snapshot is under the current user's private Fridae Studios directory in `memory/exports/<ID>`. Find the private directory under XDG config on Linux, Application Support on macOS or roaming AppData on Windows. Treat the entire snapshot as sensitive. It contains unredacted memory and history. Never commit, publish or attach it. Only counts and the archive ID are printed.

## Contents and verification

- `memory/memory.db` is a SQLite online backup including committed WAL changes and tombstones. The old JSON, reconciliation and sync files are kept separately. Live records appear as numbered Markdown files in `entries`. Their IDs, source, project and other metadata are in the manifest. The database takes precedence for this view. A JSON-only installation uses its legacy entries.
- `Knowledge` and `notes` preserve documents, pending decisions, supersession, provenance and learning history. Each `projects/<hash>` retains both legacy and current documents when present, project notes and lessons. The manifest maps these folders back to their original roots, including worktrees. Conflicting sources stay separate.
- `agents.json` and `routines.json` contain identity, notepad and reflection fields only. Settings, credentials, transcripts, service tokens and search indexes are outside the export scope. The original scheduler files remain authoritative.
- Missing projects or linked sources are listed in `pending`. Resolve them on their owning machine before retiring old readers. A dry run counts paths only. An actual export checks the database, writes into a private staging directory and checks file digests against a SHA-256 manifest. Identical snapshots reuse the same directory. Verification failure must block cutover. Checksums detect accidental changes and do not establish authorship.
- The SQLite snapshot is transactional. Markdown and job files are read individually. Stop old writers before the final snapshot and take a new export if any source changed during the first pass.

## Recovery rehearsal

Verify the archive. Work in a fresh private recovery folder. Copy its `memory` subfolder and open the recovered SQLite file read-only. Compare live and deleted counts with the manifest. Check source documents byte for byte via their manifest hashes. Use the mapping to restore the right checkout. For jobs, match the stable ID and recover only the missing notepad or reflections. Never replace the whole scheduler JSON with a projection. Keep newer work and resolve differing versions manually. Shut down writers before any live recovery. Keep SQLite database, WAL and SHM files from different snapshots separate.

## Prepare this installation

Run `memory-export --prepare` once when switching readers, after legacy writers have stopped. For a source checkout targeting installed data include `--installed`. The command performs and verifies a fresh export. Unavailable sources or failed verification prevent a completion marker. A successful run records the archive ID and preference outcome in the private memory folder as `markdown-ready.json`. Repeat calls check the manifest and reuse the result. Use `--verify` for a fresh check of every archived byte.

A missing USER.md can be seeded from explicit global house rules. Existing files stay intact. The result is `review` when sources conflict, contain unsafe content, exceed 4 KiB or 40 lines, or would revive deleted rules. Review those records in the private export. The command never writes project files, infers a profile or treats a previous job’s history as instructions. Local snapshots stay on their original host.
