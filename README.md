# GLaDOS Desktop

Персональний desktop AI-помічник для Windows. Монорепозиторій поєднує Rust/Tokio, Tauri 2 та Svelte 5 + TypeScript/Vite.

## Стек

- **Rust** — системна логіка, доступ до Windows, асинхронні задачі.
- **Tauri 2** — desktop-вікно та інтеграція frontend/backend.
- **Svelte 5 + TypeScript** — інтерфейс.
- **Vite** — dev-сервер та frontend build.
- **Tokio** — асинхронний runtime для Rust.
- **Ollama API** — асинхронний `/api/chat` адаптер і сервіс історії розмов у crate `ai`, доступні через Tauri IPC.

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

### Ollama та модель

Endpoint за замовчуванням — `http://localhost:11434`. Його можна перевизначити через `GLADOS_OLLAMA_ENDPOINT`. Модель не вибирається автоматично: задайте `GLADOS_OLLAMA_MODEL` назвою вже встановленої у вашому Ollama моделі. Наприклад, у PowerShell перед запуском:

```powershell
$env:GLADOS_OLLAMA_ENDPOINT = "http://localhost:11434"
$env:GLADOS_OLLAMA_MODEL = "<назва-встановленої-моделі>"
npm run tauri -- dev
```

Якщо модель не задана, не встановлена або Ollama недоступна, чат покаже пояснення замість зависання. Історія зберігається лише в пам’яті поточного сеансу. IPC-чату працює у Tauri-застосунку, не у звичайному browser preview.

## Структура

- `apps/desktop/src` — Svelte UI; `components`, `routes`, `stores`, `services` для подальшої розробки.
- `apps/desktop/src-tauri` — Tauri entry point, capabilities та desktop-конфігурація.
- `crates/core` — спільна логіка та типи.
- `crates/ai` — адаптери Ollama та зовнішніх AI API.
- `crates/vision`, `audio`, `system`, `memory`, `plugins` — окремі доменні модулі.
- `config`, `assets`, `docs`, `tests` — конфігурація, ресурси, документація та інтеграційні тести.

Голос, vision, plugins і персистентна пам’ять поки не реалізовані. Для запуску Tauri необхідно встановити Rust і залежності ОС, зазначені вище.
