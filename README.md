# GLaDOS Desktop

Персональний desktop AI-помічник для Windows. Монорепозиторій поєднує Rust/Tokio, Tauri 2 та Svelte 5 + TypeScript/Vite.

## Стек

- **Rust** — системна логіка, доступ до Windows, асинхронні задачі.
- **Tauri 2** — desktop-вікно та інтеграція frontend/backend.
- **Svelte 5 + TypeScript** — інтерфейс.
- **Vite** — dev-сервер та frontend build.
- **Tokio** — асинхронний runtime для Rust.
- **Ollama API** — асинхронний `/api/chat` адаптер у crate `ai`; підключення UI через Tauri-команду ще потрібно реалізувати.

## Передумови

- Node.js 20.19+ або 22.12+ та npm.
- Rust stable з Cargo (`rustup`), MSVC C++ Build Tools та WebView2 Runtime для розробки Tauri на Windows.
- Для локальних моделей: окремо встановлений Ollama і завантажена модель. Ваги моделей цим проєктом не встановлюються.

## Розробка

З кореня проєкту встановіть npm-залежності: `npm install`.

Frontend у браузері: `npm run dev`.

Перевірка та production-збірка frontend: `npm run build`.

Desktop-вікно Tauri: `npm run tauri -- dev`.

Збірка інсталятора: `npm run tauri -- build`.

## Структура

- `apps/desktop/src` — Svelte UI; `components`, `routes`, `stores`, `services` для подальшої розробки.
- `apps/desktop/src-tauri` — Tauri entry point, capabilities та desktop-конфігурація.
- `crates/core` — спільна логіка та типи.
- `crates/ai` — адаптери Ollama та зовнішніх AI API.
- `crates/vision`, `audio`, `system`, `memory`, `plugins` — окремі доменні модулі.
- `config`, `assets`, `docs`, `tests` — конфігурація, ресурси, документація та інтеграційні тести.

Rust-модулі зараз є стартовими каркасами. Для запуску Tauri необхідно встановити Rust і залежності ОС, зазначені вище.
