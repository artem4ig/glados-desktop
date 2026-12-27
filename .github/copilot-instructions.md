# GLaDOS Desktop workspace instructions

- Monorepo: Rust Cargo workspace at the root, Tauri application in `apps/desktop/src-tauri`, Svelte 5 + TypeScript + Vite frontend in `apps/desktop`.
- Keep the domain crates (`core`, `ai`, `vision`, `audio`, `system`, `memory`, `plugins`) independently scoped; put cross-cutting shared types in `core`.
- Frontend visible strings are Ukrainian. Prefer local assets and avoid sending user data to external services unless the user explicitly enables a provider.
- Do not commit API keys, model weights, or machine-specific configuration.
- Validate frontend changes with `npm run build`; validate Rust workspace changes with `cargo check` when Rust is installed.
