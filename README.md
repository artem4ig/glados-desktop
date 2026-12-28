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

Голосові компоненти вимкнені, доки користувач окремо не встановить runtime/моделі й не задасть шляхи. Проєкт нічого з цього не завантажує і не зберігає бінарні моделі в Git. Рекомендоване розміщення поза репозиторієм — `%LOCALAPPDATA%\glados-voice\`.

#### 1. Встановлення runtime та моделей (Windows)

```powershell
$voiceRoot = "$env:LOCALAPPDATA\glados-voice"
New-Item -ItemType Directory -Force -Path "$voiceRoot\whisper", "$voiceRoot\models\piper", "$voiceRoot\models\whisper", "$voiceRoot\downloads" | Out-Null

# Piper TTS 1.9.2 (GPL-3.0-or-later) в окремий Python venv (потрібен для голосів з вимогою Piper >= 1.5)
python -m venv "$voiceRoot\piper-venv"
& "$voiceRoot\piper-venv\Scripts\pip.exe" install "piper-tts==1.9.2"

# Українська модель: uk_UA-lada-medium (60.29 MiB, датасет Apache 2.0)
Invoke-WebRequest -Uri "https://huggingface.co/rhasspy/piper-voices/resolve/main/uk/uk_UA/lada/medium/uk_UA-lada-medium.onnx" -OutFile "$voiceRoot\models\piper\uk_UA-lada-medium.onnx"
Invoke-WebRequest -Uri "https://huggingface.co/rhasspy/piper-voices/resolve/main/uk/uk_UA/lada/medium/uk_UA-lada-medium.onnx.json" -OutFile "$voiceRoot\models\piper\uk_UA-lada-medium.onnx.json"

# Англійська модель: en_GB-cori-medium (60.29 MiB, датасет CC BY 4.0)
Invoke-WebRequest -Uri "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_GB/cori/medium/en_GB-cori-medium.onnx" -OutFile "$voiceRoot\models\piper\en_GB-cori-medium.onnx"
Invoke-WebRequest -Uri "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_GB/cori/medium/en_GB-cori-medium.onnx.json" -OutFile "$voiceRoot\models\piper\en_GB-cori-medium.onnx.json"

# whisper.cpp b5907 CPU x64 (MIT, 8.74 MiB) — залишає GPU VRAM вільною для Ollama
Invoke-WebRequest -Uri "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip" -OutFile "$voiceRoot\downloads\whisper-bin-x64.zip"
Expand-Archive -Path "$voiceRoot\downloads\whisper-bin-x64.zip" -DestinationPath "$voiceRoot\whisper" -Force

# Multilingual модель ggml-base.bin (MIT, 141.10 MiB; опційний апгрейд для кращої української: ggml-small-q5_1.bin, 181.28 MiB)
Invoke-WebRequest -Uri "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin" -OutFile "$voiceRoot\models\whisper\ggml-base.bin"
```

#### 2. Налаштування та запуск (для поточної сесії PowerShell)

```powershell
$env:GLADOS_OLLAMA_ENDPOINT = "http://localhost:11434"
$env:GLADOS_OLLAMA_MODEL = "qwen2.5:3b"
$env:GLADOS_PIPER_EXECUTABLE = "$env:LOCALAPPDATA\glados-voice\piper-venv\Scripts\piper.exe"
$env:GLADOS_PIPER_UK_MODEL = "$env:LOCALAPPDATA\glados-voice\models\piper\uk_UA-lada-medium.onnx"
$env:GLADOS_PIPER_EN_MODEL = "$env:LOCALAPPDATA\glados-voice\models\piper\en_GB-cori-medium.onnx"
$env:GLADOS_WHISPER_EXECUTABLE = "$env:LOCALAPPDATA\glados-voice\whisper\Release\whisper-cli.exe"
$env:GLADOS_WHISPER_MODEL = "$env:LOCALAPPDATA\glados-voice\models\whisper\ggml-base.bin"
npm run tauri -- dev
```

`GLADOS_PIPER_MODEL` можна вказати як спільну fallback-модель, якщо потрібна лише одна мова. Piper CLI має підтримувати `-m MODEL -f OUTPUT.wav -- TEXT` (`piper-tts` 1.5+ / `OHF-Voice/piper1-gpl`); застарілий `rhasspy/piper 2023.11.14-2` несумісний із моделями на кшталт `uk_UA-lada-medium` і `en_GB-alba-medium`. whisper.cpp викликається через `whisper-cli.exe` із `-l auto` для автовизначення української/англійської (потрібна multilingual ggml-модель, не `.en`-варіант).

**Вибір рушіїв і ліцензії:** Piper (`OHF-Voice/piper1-gpl`, GPL-3.0-or-later) — локальний neural TTS із малим CPU footprint; для кожної моделі перевіряйте власну ліцензію датасету в `MODEL_CARD` (для `uk_UA-lada-medium` — Apache 2.0, для `en_GB-cori-medium` — CC BY 4.0). whisper.cpp і моделі `ggml-*` — MIT. На 4 GB VRAM (напр., GTX 1650) / 16 GB RAM оптимально запускати whisper.cpp на CPU, залишаючи GPU повністю під Ollama.

#### 3. Поведінка та усунення проблем

- Мікрофон відкривається тільки після натискання/утримання кнопки голосу; «Скасувати» відкидає аудіо. Озвучення вимкнене за замовчуванням і вмикається перемикачем. Не використовуються записи Portal чи клоновані голоси.
- **«Не налаштовано Piper/whisper.cpp»:** перевірте, що змінні `GLADOS_PIPER_*` і `GLADOS_WHISPER_*` задані у тому самому вікні PowerShell, з якого запущено `npm run tauri -- dev`, а шляхи вказують на існуючі файли (поруч із `*.onnx` має лежати відповідний `*.onnx.json`).
- **Помилка запуску Piper або несподіване завершення:** переконайтесь, що використовується `piper-tts` ≥ 1.5 з venv, а не старий `rhasspy/piper`.
- **Погана якість українського розпізнавання або спотворення власних назв (наприклад, *GLaDOS*):** `ggml-base.bin` оптимізована для швидкості; для кращої точності спробуйте `ggml-small-q5_1.bin` (`181.28 MiB`, теж CPU).
- **Мікрофон недоступний:** перевірте активний пристрій вводу за замовчуванням у Windows та дозвіл *Настройки → Конфіденційність і захист → Мікрофон* для desktop-застосунків.
- **Конфлікт аудіо/пам’яті поруч із Ollama:** використовуйте CPU-збірку `whisper-bin-x64.zip`, щоб не відбирати VRAM у `qwen2.5:3b` (`~2.2–2.6 GB` на GTX 1650).

## Структура

- `apps/desktop/src` — Svelte UI; `components`, `routes`, `stores`, `services` для подальшої розробки.
- `apps/desktop/src-tauri` — Tauri entry point, capabilities та desktop-конфігурація.
- `crates/core` — спільна логіка та типи.
- `crates/ai` — адаптери Ollama та зовнішніх AI API.
- `crates/vision`, `audio`, `system`, `memory`, `plugins` — окремі доменні модулі.
- `config`, `assets`, `docs`, `tests` — конфігурація, ресурси, документація та інтеграційні тести.

Vision, plugins і персистентна пам’ять поки не реалізовані. Для запуску Tauri необхідно встановити Rust і залежності ОС, зазначені вище.
