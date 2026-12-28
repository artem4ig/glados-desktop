# GLaDOS Desktop

Персональний desktop AI-помічник для Windows. Монорепозиторій поєднує Rust/Tokio, Tauri 2 та Svelte 5 + TypeScript/Vite.

## Стек

- **Rust** — системна логіка, доступ до Windows, асинхронні задачі.
- **Tauri 2** — desktop-вікно та інтеграція frontend/backend.
- **Svelte 5 + TypeScript** — інтерфейс.
- **Vite** — dev-сервер та frontend build.
- **Tokio** — асинхронний runtime для Rust.
- **Ollama API** — streaming `/api/chat`, список встановлених моделей через `/api/tags` та історія розмов у пам’яті сеансу.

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

Під час роботи моделі можна перемикати в селекторі чату; встановлення/завантаження моделей із застосунку не підтримується. Відповідь надходить частинами, а кнопка «Зупинити» скасовує поточний HTTP stream без запису неповного ходу до історії.

### Voice Engine (optional, push-to-talk)

Голосові компоненти вимкнені, доки користувач окремо не встановить runtime/моделі й не задасть шляхи. Проєкт нічого з цього не завантажує. У PowerShell перед запуском задайте:

```powershell
$env:GLADOS_PIPER_EXECUTABLE = "C:\path\to\piper.exe"
$env:GLADOS_PIPER_EN_MODEL = "C:\path\to\en_US-voice-medium.onnx"
$env:GLADOS_PIPER_UK_MODEL = "C:\path\to\uk_UA-voice-medium.onnx"
$env:GLADOS_WHISPER_EXECUTABLE = "C:\path\to\whisper-cli.exe"
$env:GLADOS_WHISPER_MODEL = "C:\path\to\ggml-base.bin"
npm run tauri -- dev
```

`GLADOS_PIPER_MODEL` можна вказати як спільну fallback-голосову модель, якщо потрібна лише одна мова. Piper CLI має підтримувати `-m MODEL -f OUTPUT.wav -- TEXT`; актуальний пакет Piper встановлює CLI-команди `piper` і `piper-tts`. whisper.cpp має бути зібраний із CLI `whisper-cli.exe`; для української та англійської потрібна multilingual ggml-модель (не `.en`-варіант). Автовизначення мови передається через `-l auto`.

**Вибір рушіїв:** Piper — локальний neural TTS з малим CPU footprint; офіційний каталог має українські (`uk_UA`) і англійські (`en_GB`, `en_US`) голоси, але доступні якості й характер залежать від конкретного голосу. whisper.cpp підтримує Windows, CPU inference, multilingual recognition та auto language detection; на 4 GB VRAM / 16 GB RAM варто почати з multilingual `base`, а потім оцінити quantized `small` на цільовій машині. CUDA для першої інтеграції не потрібна. Piper код ліцензований GPL-3.0-or-later, Whisper/whisper.cpp — MIT; окремо перевіряйте ліцензію кожного голосу/ваг перед використанням чи розповсюдженням.

Мікрофон відкривається тільки після натискання/утримання кнопки голосу. Відпускання або «Завершити запис» запускає локальне розпізнавання; «Скасувати» відкидає аудіо. Озвучення вимкнене за замовчуванням і вмикається перемикачем. Не використовуються записи Portal чи клоновані голоси.

## Структура

- `apps/desktop/src` — Svelte UI; `components`, `routes`, `stores`, `services` для подальшої розробки.
- `apps/desktop/src-tauri` — Tauri entry point, capabilities та desktop-конфігурація.
- `crates/core` — спільна логіка та типи.
- `crates/ai` — адаптери Ollama та зовнішніх AI API.
- `crates/vision`, `audio`, `system`, `memory`, `plugins` — окремі доменні модулі.
- `config`, `assets`, `docs`, `tests` — конфігурація, ресурси, документація та інтеграційні тести.

Vision, plugins і персистентна пам’ять поки не реалізовані. Для запуску Tauri необхідно встановити Rust і залежності ОС, зазначені вище.
