<script lang="ts">
  import { onMount, tick } from 'svelte'
  import {
    clearConversation,
    cancelVoiceInput,
    finishVoiceRecording,
    getCompanionStatus,
    getConversationHistory,
    getOllamaModels,
    getAudioStatus,
    sendMessage,
    setAudioSettings,
    setActiveModel,
    startVoiceRecording,
    stopSpeaking,
    stopGeneration,
    type OllamaModelStatus,
    type AudioSettings,
    type AudioStatus,
    type CompanionState,
    type CompanionStatus,
    type ConversationMessage,
    type TtsBackend,
  } from './services/companion'
  import './chat.css'

  let companionStatus = $state<CompanionStatus | null>(null)
  let messages = $state<ConversationMessage[]>([])
  let streamingResponse = $state('')
  let draft = $state('')
  let errorMessage = $state('')
  let isInitializing = $state(true)
  let isSending = $state(false)
  let isClearing = $state(false)
  let isLoadingModels = $state(true)
  let isSwitchingModel = $state(false)
  let modelStatus = $state<OllamaModelStatus | null>(null)
  let selectedModel = $state('')
  let activeRequestId = $state<string | null>(null)
  let audioStatus = $state<AudioStatus | null>(null)
  let isVoiceRecording = $state(false)
  let isVoiceProcessing = $state(false)
  let voicePoll: number | null = null
  let messageList: HTMLDivElement

  const stateLabels: Record<CompanionState, string> = {
    idle: 'Очікує',
    listening: 'Слухає',
    thinking: 'Обмірковує',
    speaking: 'Говорить',
    error: 'Помилка',
  }

  onMount(() => {
    void loadConversation()
  })

  async function loadConversation() {
    isInitializing = true
    errorMessage = ''
    try {
      const [status, history, audio] = await Promise.all([
        getCompanionStatus(),
        getConversationHistory(),
        getAudioStatus(),
      ])
      companionStatus = status
      messages = history
      audioStatus = audio
      await refreshModels()
    } catch (error) {
      errorMessage = errorText(error)
    } finally {
      isInitializing = false
    }
  }

  async function refreshModels() {
    isLoadingModels = true
    try {
      modelStatus = await getOllamaModels()
      selectedModel = modelStatus.activeModel
    } catch (error) {
      errorMessage = errorText(error)
    } finally {
      isLoadingModels = false
    }
  }

  async function selectModel(model: string) {
    if (!model || isSending || isSwitchingModel) return
    const previousModel = selectedModel
    selectedModel = model
    isSwitchingModel = true
    errorMessage = ''
    try {
      modelStatus = await setActiveModel(model)
      selectedModel = modelStatus.activeModel
    } catch (error) {
      selectedModel = previousModel
      errorMessage = errorText(error)
    } finally {
      isSwitchingModel = false
    }
  }

  async function refreshStatus() {
    try {
      const [status, audio] = await Promise.all([getCompanionStatus(), getAudioStatus()])
      companionStatus = status
      audioStatus = audio
    } catch {
      // Keep the last known state while an in-flight request is being polled.
    }
  }

  async function beginVoiceRecording() {
    if (isVoiceRecording || isVoiceProcessing || isSending || isInitializing) return
    errorMessage = ''
    isVoiceRecording = true
    try {
      audioStatus = await startVoiceRecording()
      voicePoll = window.setInterval(() => void refreshStatus(), 300)
    } catch (error) {
      isVoiceRecording = false
      errorMessage = errorText(error)
      await refreshStatus()
    }
  }

  async function finishVoiceTurn() {
    if (!isVoiceRecording || isVoiceProcessing) return
    isVoiceRecording = false
    isVoiceProcessing = true
    errorMessage = ''
    try {
      const transcript = await finishVoiceRecording()
      await refreshStatus()
      isVoiceProcessing = false
      if (transcript.trim()) {
        draft = transcript
        await sendCurrentMessage()
      }
    } catch (error) {
      errorMessage = errorText(error)
    } finally {
      isVoiceProcessing = false
      if (voicePoll !== null) window.clearInterval(voicePoll)
      voicePoll = null
      await refreshStatus()
    }
  }

  async function cancelVoiceTurn() {
    if (!isVoiceRecording && !isVoiceProcessing) return
    errorMessage = ''
    try {
      audioStatus = await cancelVoiceInput()
      isVoiceRecording = false
      isVoiceProcessing = false
    } catch (error) {
      errorMessage = errorText(error)
    } finally {
      if (voicePoll !== null) window.clearInterval(voicePoll)
      voicePoll = null
      await refreshStatus()
    }
  }

  async function updateAudioPreferences(patch: Partial<AudioSettings>) {
    const current = audioStatus?.settings
    try {
      audioStatus = await setAudioSettings({
        autoTts: patch.autoTts ?? current?.autoTts ?? false,
        volume: patch.volume ?? current?.volume ?? 0.8,
        ttsBackend: patch.ttsBackend ?? current?.ttsBackend ?? 'auto',
        speakingRate: patch.speakingRate ?? current?.speakingRate ?? 0.86,
        pauseMs: patch.pauseMs ?? current?.pauseMs ?? 480,
        expressiveness: patch.expressiveness ?? current?.expressiveness ?? 0.55,
        stability: patch.stability ?? current?.stability ?? 0.75,
        subtleSynth: patch.subtleSynth ?? current?.subtleSynth ?? 0.18,
      })
    } catch (error) {
      errorMessage = errorText(error)
    }
  }

  async function stopSpeech() {
    try {
      audioStatus = await stopSpeaking()
    } catch (error) {
      errorMessage = errorText(error)
    }
  }

  function handleMicClick(event: MouseEvent) {
    // Pointer press/release handles mouse/touch hold-to-talk; detail=0 is keyboard activation.
    if (event.detail === 0) {
      if (isVoiceRecording) void finishVoiceTurn()
      else void beginVoiceRecording()
    }
  }

  async function sendCurrentMessage() {
    const content = draft.trim()
    if (!content || isSending || isInitializing) return

    const requestId = crypto.randomUUID()
    activeRequestId = requestId
    draft = ''
    streamingResponse = ''
    errorMessage = ''
    messages = [...messages, { role: 'user', content }]
    isSending = true
    const statusPoll = window.setInterval(() => void refreshStatus(), 300)
    await scrollToLatest()

    try {
      const response = await sendMessage(content, requestId, (chunk) => {
        streamingResponse += chunk
        void scrollToLatest()
      })
      messages = [...messages, response]
    } catch (error) {
      errorMessage = errorText(error)
      draft = content
      try {
        messages = await getConversationHistory()
      } catch {
        // Keep the visible transcript if history could not be reloaded.
      }
    } finally {
      window.clearInterval(statusPoll)
      isSending = false
      streamingResponse = ''
      activeRequestId = null
      await refreshStatus()
      try {
        messages = await getConversationHistory()
      } catch {
        // Keep the visible transcript if history could not be reloaded.
      }
      await scrollToLatest()
    }
  }

  async function stopCurrentGeneration() {
    if (!activeRequestId) return
    try {
      await stopGeneration(activeRequestId)
    } catch (error) {
      errorMessage = errorText(error)
    }
  }

  async function clearHistory() {
    if (isSending || isClearing) return

    isClearing = true
    errorMessage = ''
    try {
      await clearConversation()
      messages = []
    } catch (error) {
      errorMessage = errorText(error)
    } finally {
      isClearing = false
    }
  }

  function handleSubmit(event: SubmitEvent) {
    event.preventDefault()
    void sendCurrentMessage()
  }

  function handleComposerKeydown(event: KeyboardEvent) {
    if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault()
      void sendCurrentMessage()
    }
  }

  async function scrollToLatest() {
    await tick()
    if (messageList) messageList.scrollTop = messageList.scrollHeight
  }

  function errorText(error: unknown): string {
    if (error instanceof Error) return error.message
    if (typeof error === 'string') return error
    return JSON.stringify(error)
  }
</script>

<svelte:head>
  <title>Розмова з GLaDOS</title>
  <meta name="description" content="Локальна AI-розмова з GLaDOS Desktop." />
</svelte:head>

<div class="chat-shell">
  <aside class="chat-sidebar">
    <a class="chat-brand" href="#conversation" aria-label="GLaDOS Desktop">
      <span class="chat-brand-mark">G</span>
      <span><strong>GLaDOS</strong><small>DESKTOP</small></span>
      <span class={`sidebar-presence ${companionStatus ? 'online' : ''}`}></span>
    </a>

    <div class="chat-sidebar-label">РОБОЧИЙ ПРОСТІР</div>
    <button class="chat-nav active"><span>◌</span> Розмова</button>

    <div class="chat-sidebar-bottom">
      <div class="ollama-note">
        <span class="ollama-glyph">✳</span>
        <div><strong>Ollama</strong><small>Локальний AI-провайдер</small></div>
      </div>
      <div class="privacy-note"><span>⌑</span> Історія зберігається лише в пам’яті сеансу</div>
    </div>
  </aside>

  <main id="conversation" class="chat-main">
    <header class="chat-topbar">
      <div class="chat-heading"><span class="heading-icon">◌</span><div><strong>Розмова</strong><small>{companionStatus ? `${companionStatus.activePersonality.name} · Особистий простір` : 'Особистий простір'}</small></div></div>
      <div class="chat-top-actions">
        <label class="model-picker-label" for="model-picker">МОДЕЛЬ</label>
        <select
          id="model-picker"
          class="model-picker"
          value={selectedModel}
          disabled={isLoadingModels || isSwitchingModel || isSending || isVoiceRecording || isVoiceProcessing || !modelStatus?.models.length}
          onchange={(event) => void selectModel(event.currentTarget.value)}
        >
          {#if selectedModel && !modelStatus?.models.some((model) => model.name === selectedModel)}
            <option value={selectedModel}>{selectedModel} · недоступна</option>
          {/if}
          {#each modelStatus?.models ?? [] as model}
            <option value={model.name}>{model.name}</option>
          {/each}
          {#if !modelStatus?.models.length}<option value="">{isLoadingModels ? 'Завантаження моделей…' : 'Моделі не знайдені'}</option>{/if}
        </select>
        {#if isSwitchingModel}<span class="model-loading">Оновлення…</span>{/if}
        <span class={`chat-state-pill ${companionStatus?.state ?? 'offline'}`}>
          <i></i>{companionStatus ? stateLabels[companionStatus.state] : isInitializing ? 'Підключення…' : 'Немає з’єднання'}
        </span>
        <button class="clear-button" disabled={isSending || isVoiceRecording || isVoiceProcessing || isClearing || messages.length === 0} onclick={clearHistory}>
          {isClearing ? 'Очищення…' : 'Очистити розмову'}
        </button>
      </div>
    </header>

    <section class="conversation-content" aria-label="Чат з GLaDOS">
      <div class="conversation-intro">
        <div class="assistant-orb"><span>G</span><i></i></div>
        <div class="intro-kicker">ВАШ ПЕРСОНАЛЬНИЙ AI</div>
        <h1>GLaDOS<span>.</span></h1>
        <p>{companionStatus?.activePersonality.description ?? 'Готова до розмови.'}</p>
        <div class="intro-personality">Особистість <strong>{companionStatus?.activePersonality.name ?? 'Завантаження…'}</strong></div>
      </div>

      {#if isInitializing}
        <div class="conversation-loading" role="status"><span></span><span></span><span></span> Завантаження розмови…</div>
      {:else if messages.length === 0}
        <div class="empty-chat"><span>✧</span><strong>З чого почнемо?</strong><p>Напишіть повідомлення, щоб почати розмову з GLaDOS.</p></div>
      {/if}

      <div class="message-list" bind:this={messageList} aria-live="polite" aria-relevant="additions">
        {#each messages as message, index (`${message.role}-${index}`)}
          <article class={`message-row ${message.role}`}>
            {#if message.role === 'assistant'}<div class="message-avatar">G</div>{/if}
            <div class="message-body">
              <div class="message-author">{message.role === 'assistant' ? 'GLaDOS' : 'Ви'}</div>
              <div class="message-bubble">{message.content}</div>
            </div>
            {#if message.role === 'user'}<div class="user-avatar">В</div>{/if}
          </article>
        {/each}
        {#if isSending}
          <article class="message-row assistant">
            <div class="message-avatar">G</div>
            <div class="message-body"><div class="message-author">GLaDOS</div>{#if streamingResponse}<div class="message-bubble streaming-bubble">{streamingResponse}<span class="stream-cursor"></span></div>{:else}<div class="thinking-bubble" role="status"><span></span><span></span><span></span><em>Обмірковую відповідь…</em></div>{/if}</div>
          </article>
        {/if}
      </div>

      {#if errorMessage}<div class="chat-error" role="alert"><span>!</span><p>{errorMessage}</p><button aria-label="Закрити повідомлення" onclick={() => (errorMessage = '')}>×</button></div>{/if}

      <form class="composer" onsubmit={handleSubmit}>
        <label class="sr-only" for="message-input">Ваше повідомлення</label>
        <textarea
          id="message-input"
          bind:value={draft}
          onkeydown={handleComposerKeydown}
          placeholder="Напишіть повідомлення GLaDOS…"
          rows="1"
          disabled={isSending || isInitializing}
        ></textarea>
        <div class="composer-footer">
          <span>Enter — надіслати <b>·</b> Shift + Enter — новий рядок</span>
          {#if isSending && audioStatus?.state === 'speaking'}
            <button class="stop-button" type="button" onclick={stopSpeech} aria-label="Зупинити мовлення"><span></span> Зупинити мовлення</button>
          {:else if isSending}
            <button class="stop-button" type="button" onclick={stopCurrentGeneration} aria-label="Зупинити генерацію"><span></span> Зупинити</button>
          {:else}
          <button class="send-button" type="submit" disabled={isInitializing || !draft.trim()} aria-label="Надіслати повідомлення">
            {#if isSending}<span class="send-spinner"></span>{:else}<span>↑</span>{/if}
          </button>
          {/if}
        </div>
      </form>
      <div class="voice-controls" aria-label="Голосові налаштування">
        <div class="voice-actions">
          <button
            class={`microphone-button ${isVoiceRecording ? 'recording' : ''} ${isVoiceProcessing ? 'processing' : ''}`}
            type="button"
            disabled={!audioStatus?.sttAvailable || isVoiceProcessing || isSending || isInitializing}
            onpointerdown={(event) => { if (event.button === 0) void beginVoiceRecording() }}
            onpointerup={() => void finishVoiceTurn()}
            onpointerleave={() => { if (isVoiceRecording) void finishVoiceTurn() }}
            onpointercancel={cancelVoiceTurn}
            onclick={handleMicClick}
            aria-label="Натисніть і утримуйте для запису голосу"
          ><span>{isVoiceProcessing ? '◌' : '🎙'}</span> {isVoiceProcessing ? 'Обробка…' : isVoiceRecording ? 'Слухаю — відпустіть для завершення' : 'Утримуйте для голосу'}</button>
          {#if isVoiceRecording}
            <button class="voice-stop-button" type="button" onclick={finishVoiceTurn} aria-label="Завершити запис"><span></span> Завершити</button>
            <button class="voice-cancel-button" type="button" onclick={cancelVoiceTurn} aria-label="Скасувати запис">Скасувати</button>
          {/if}
          {#if isSending && audioStatus?.state === 'speaking'}
            <span class="audio-mode speaking"><i></i> GLaDOS говорить</span>
            <button class="voice-cancel-button" type="button" onclick={stopSpeech}>Зупинити мовлення</button>
          {:else if isVoiceRecording}
            <span class="audio-mode listening"><i></i> Слухаю</span>
          {:else if isVoiceProcessing}
            <span class="audio-mode processing"><i></i> Розпізнаю мовлення</span>
          {/if}
        </div>
        <label class="auto-tts-control">
          <input
            type="checkbox"
            checked={audioStatus?.settings.autoTts ?? false}
            disabled={!audioStatus?.ttsAvailable || isSending}
            onchange={(event) => void updateAudioPreferences({ autoTts: event.currentTarget.checked })}
          />
          <span>Автоозвучення</span>
        </label>
        <label class="volume-control" for="voice-backend">
          <span>Голос</span>
          <select
            id="voice-backend"
            class="model-picker"
            value={audioStatus?.settings.ttsBackend ?? 'auto'}
            disabled={!audioStatus?.ttsAvailable || isSending}
            onchange={(event) => void updateAudioPreferences({ ttsBackend: event.currentTarget.value as TtsBackend })}
          >
            <option value="auto">Auto (EN Kokoro · RU TeraTTS · UK Piper)</option>
            <option value="kokoro" disabled={!audioStatus?.kokoroAvailable}>Kokoro (EN)</option>
            <option value="tera_tts" disabled={!audioStatus?.terattsAvailable}>GLaDOS RU (TeraTTS)</option>
            <option value="piper" disabled={!audioStatus?.piperAvailable}>Piper (fallback)</option>
          </select>
          <span class="active-backend-label">Активний: {audioStatus?.activeTtsBackend ?? 'перевірка…'}</span>
        </label>
        <label class="volume-control" for="voice-rate">
          <span>Темп</span>
          <input
            id="voice-rate"
            type="range"
            min="0.65"
            max="1.25"
            step="0.02"
            value={audioStatus?.settings.speakingRate ?? 0.86}
            disabled={!audioStatus?.ttsAvailable}
            oninput={(event) => void updateAudioPreferences({ speakingRate: Number(event.currentTarget.value) })}
          />
          <span>{(audioStatus?.settings.speakingRate ?? 0.86).toFixed(2)}×</span>
        </label>
        <label class="volume-control" for="voice-volume">
          <span>Гучність</span>
          <input
            id="voice-volume"
            type="range"
            min="0"
            max="1"
            step="0.05"
            value={audioStatus?.settings.volume ?? 0.8}
            disabled={!audioStatus?.ttsAvailable}
            oninput={(event) => void updateAudioPreferences({ volume: Number(event.currentTarget.value) })}
          />
          <span>{Math.round((audioStatus?.settings.volume ?? 0.8) * 100)}%</span>
        </label>
      </div>
      {#if audioStatus && (!audioStatus.sttAvailable || !audioStatus.ttsAvailable)}
        {#if !audioStatus.sttAvailable}<p class="audio-engine-hint">STT: {audioStatus.sttMessage}</p>{/if}
        {#if !audioStatus.ttsAvailable}<p class="audio-engine-hint">TTS: {audioStatus.ttsMessage}</p>{/if}
      {/if}
      {#if audioStatus && !audioStatus.terattsAvailable}<p class="audio-engine-hint">GLaDOS RU (TeraTTS): {audioStatus.terattsMessage}</p>{/if}
      {#if audioStatus?.lastError}<p class="audio-error" role="alert">{audioStatus.lastError.message}</p>{/if}
      <p class="chat-disclaimer">{modelStatus?.activeModel ? `Активна модель: ${modelStatus.activeModel}` : 'Оберіть встановлену Ollama-модель для початку розмови.'}</p>
    </section>
  </main>
</div>

<style>
  :global(.composer textarea) {
    font-family: inherit;
    font-size: 11px;
    line-height: 1.6;
  }
</style>
