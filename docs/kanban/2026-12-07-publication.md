# Board · Publishing Porter from a new history

**Plan:** [docs/superpowers/plans/2026-12-07-publication.md](../superpowers/plans/2026-12-07-publication.md)
**Created:** 2026-12-07 12:30
**Updated:** 2026-12-08 17:55 UTC
**Progress:** 11 / 12

## Day of publication
- [x] 1 · Pick the commit, freeze every clone (sweep + pushurl) · done 2026-12-07
- [x] 2 · Back up the full history (bundle, mirror removed) · done 2026-12-07
- [x] 3 · Re-audit the final main, build the public history · done 2026-12-07
- [x] 4 · Rename to porter-private, re-point every clone · done 2026-12-07
- [x] 5 · Create porter-staging (private, Actions off), push · done 2026-12-07
- [x] 6 · Settings before the switch · done 2026-12-07
- [x] 7 · Rename to porter, gate A, make public, gate B · done 2026-12-07
- [x] 8 · Branch protection, reporting, Actions on, one full run · done 2026-12-08 (full matrix green, run 48003691172)
- [x] 9 · After publication: $id, passport, spec · done 2026-12-07
- [x] 10 · First release: release.yml dry run, tag, publish-macos.sh · done 2026-12-08 17:50 (dry run 48014522056, release 48094802674; install.sh checked on macOS arm64 and Linux arm64)
- [x] 11 · Homebrew tap: render, brew audit, brew install · done 2026-12-08 (MANikishin/homebrew-porter; audit --strict --online clean and install + test from the tap in Linuxbrew; on the author's Mac brew refuses until the Command Line Tools are updated)
- [ ] 12 · Windows checks by hand (PS 5.1 TLS, task, waits, restore)
