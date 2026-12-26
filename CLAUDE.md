# Claude project guide

Start with [docs/HANDOFF.md](docs/HANDOFF.md). It is the current-state index,
lists recently merged work and what it still needs validated, and gives a safe
continuation order. Do not assume the working tree is clean or discard changes
you did not make.

## What this repository is

4-Play is a distributed retro-arcade platform. A Rust control plane allocates
games to Linux runtime hosts; a host agent supervises one isolated MAME session
runtime per game; browser and native seats discover, start, join, spectate, and
send input. WebRTC is the current browser media path. The authoritative emulator
state remains on the runtime host.

## Read before changing behavior

1. `docs/HANDOFF.md` — checkout-specific status, risks, validation, and next work.
2. `docs/TODO.md` — active product backlog.
3. `docs/architecture/ARCHITECTURE.md` and `docs/architecture/DOMAIN-MODEL.md` —
   boundaries and ownership.
4. The relevant document under `docs/design/`, `docs/testing/`, or
   `docs/operations/` for the slice being changed.
5. `CONTRIBUTING.md` and `SECURITY.md`.

`docs/STATUS.md` and the root `README.md` contain valuable implementation
history, but parts lag the newer browser/WAN/Admin work. Prefer code, tests,
`docs/HANDOFF.md`, and the dated testing/operations records when they conflict.

## Non-negotiable constraints

- Never commit ROMs, BIOS files, CHDs, saves, copyrighted game media, or secrets.
- Do not let clients supply executable paths or emulator arguments.
- Keep the control plane separate from the real-time media/input data plane.
- A seat is thin: it never owns authoritative emulator or game state.
- Preserve session, controller, process, save, port, and temporary-file isolation.
- Treat browser seats and networks as untrusted. Keep credentials out of URLs,
  logs, generated browser assets, and source control.
- Runtime/session code is Linux-specific. A native Windows workspace-wide Cargo
  build is not a meaningful validation target.
- Update the relevant design, test, operations, and status documentation with
  behavior changes; add an ADR for boundary/protocol/persistence/security changes.

## Working conventions

- Use focused Cargo packages on Windows, especially
  `cargo test -p control-plane-server`.
- Run the full Rust workspace and Linux smoke/soak scripts on the reference Linux
  host documented under `docs/operations/` and `docs/testing/`.
- Browser tests are Node's built-in test runner (`node --test tools/test-*.cjs`);
  some real-browser checks require Chrome/Edge and synthetic local fixtures.
- Rust 2024 edition is used throughout. Run `cargo fmt --all` before finalizing
  Rust changes, but inspect the diff so unrelated user edits are not swept in.
- Static browser/Admin assets are embedded by the control-plane binary, so a
  server rebuild/restart is required after changing them.
- Keep changes focused and preserve the versioned `/api/v1` boundary.

