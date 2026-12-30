## Project

**Geode**

Geode is a local-first Markdown notes app (Tauri 2 + Rust + React + TypeScript) that uses **git as an automatic, invisible memory**: every meaningful change is versioned so nothing is ever lost and users can experiment without fear. It competes with Obsidian; its differentiator is **non-destructive editing** with a human UX layered over git (the user never needs to know git is the engine).

**Core Value:** "you can never lose anything" and "you can experiment without fear." If everything else fails, this must hold.

**The Electron version is deprecated.** It lives on the `electron` branch and gets no new work. Everything goes here, in Tauri. `.planning/codebase` and older `.planning` documents describe the Electron version.

Read `docs/ARCHITECTURE.md` first: modules, the window/Rust contract, and how to publish a version.

## Constraints

- **Security**: the window never touches disk or network. Everything goes through `src/shared/ipc.ts` → `bridge.ts` → `src-tauri/src/ipc.rs`, which validates its arguments. Keep the strict CSP (no `unsafe-eval`).
- **Change detection** hashes real content against HEAD blobs, never mtime and size (loses same-size same-second edits).
- **Writes** to notes go through `fsx::atomic_write`. Anything that rewrites notes saves a version first.
- **Cost**: AI cost is user-visible; automatic and safety snapshots must not invoke AI.
- **Do not change** the identifier `uy.o7labs.geode-rs` nor the credential names in `settings.rs`: installed copies would lose their settings.
- **Updates** are signed. The private key never goes in the repo; losing it strands every installed copy.

## Commands

- `npm run dev`: development app, with its own settings
- `npm run typecheck`, `npm test`: window
- `npm run test:rust`: everything else (needs `npm run build:ui` once, for `dist`)
- `npm run build`: installer

`GEODE_DIR` changes the data folder, for testing.

## Conventions

- Code comments in Spanish. TypeScript strict, explicit return types on exported functions, `import type` for types.
- UI strings are written in Spanish as the source text and wrapped in `t()` / `tx()` from `@shared/i18n` (English in `src/shared/i18n/en/*.ts`; `tests/i18n.test.ts` enforces it). Never call `t()` at module top level. Rust uses the same dictionary through `i18n::t` / `tf`.
- Titles and buttons: capital letter only at the start; buttons are verb + noun ("Guardar versión").
- The interface says "cuaderno", "nota", "versión"; git words only in Modo Avanzado.
- Icons are Lucide (monochrome `currentColor`), never emojis. Teal `--head` is the past, violet `--accent` is actions.
- CSS classes in kebab-case. Components in PascalCase, functions in camelCase, constants in UPPER_SNAKE_CASE.
- Errors shown to the person are in Spanish, specific and actionable.
- Rust tests go next to the code; window tests in `tests/` (Vitest).

<!-- GSD:skills-start source:skills/ -->

## Project Skills

No project skills found. Add skills to any of: `.claude/skills/`, `.agents/skills/`, `.cursor/skills/`, `.github/skills/`, or `.codex/skills/` with a `SKILL.md` index file.
<!-- GSD:skills-end -->

<!-- GSD:workflow-start source:GSD defaults -->

## GSD Workflow Enforcement

Before using Edit, Write, or other file-changing tools, start work through a GSD command so planning artifacts and execution context stay in sync.

Use these entry points:

- `/gsd-quick` for small fixes, doc updates, and ad-hoc tasks
- `/gsd-debug` for investigation and bug fixing
- `/gsd-execute-phase` for planned phase work

Do not make direct repo edits outside a GSD workflow unless the user explicitly asks to bypass it.
<!-- GSD:workflow-end -->

<!-- GSD:profile-start -->

## Developer Profile

> Profile not yet configured. Run `/gsd-profile-user` to generate your developer profile.
> This section is managed by `generate-claude-profile` -- do not edit manually.
<!-- GSD:profile-end -->
