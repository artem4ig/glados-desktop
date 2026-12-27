<script lang="ts">
  import { onMount, tick } from 'svelte'
  import {
    clearConversation,
    getCompanionStatus,
    getConversationHistory,
    sendMessage,
    type CompanionState,
    type CompanionStatus,
    type ConversationMessage,
  } from './services/companion'
  import './chat.css'

  let companionStatus = $state<CompanionStatus | null>(null)
  let messages = $state<ConversationMessage[]>([])
  let draft = $state('')
  let errorMessage = $state('')
  let isInitializing = $state(true)
  let isSending = $state(false)
  let isClearing = $state(false)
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
      const [status, history] = await Promise.all([
        getCompanionStatus(),
        getConversationHistory(),
      ])
      companionStatus = status
      messages = history
    } catch (error) {
      errorMessage = errorText(error)
    } finally {
      isInitializing = false
    }
  }

  async function refreshStatus() {
    try {
      companionStatus = await getCompanionStatus()
    } catch {
      // Keep the last known state while an in-flight request is being polled.
    }
  }

  async function sendCurrentMessage() {
    const content = draft.trim()
    if (!content || isSending || isInitializing) return

    draft = ''
    errorMessage = ''
    messages = [...messages, { role: 'user', content }]
    isSending = true
    const statusPoll = window.setInterval(() => void refreshStatus(), 300)
    await scrollToLatest()

    try {
      const response = await sendMessage(content)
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
      await refreshStatus()
      await scrollToLatest()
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
      <div class="chat-heading"><span class="heading-icon">◌</span><div><strong>Розмова</strong><small>Особистий простір</small></div></div>
      <div class="chat-top-actions">
        <span class={`chat-state-pill ${companionStatus?.state ?? 'offline'}`}>
          <i></i>{companionStatus ? stateLabels[companionStatus.state] : isInitializing ? 'Підключення…' : 'Немає з’єднання'}
        </span>
        <button class="clear-button" disabled={isSending || isClearing || messages.length === 0} onclick={clearHistory}>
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
            <div class="message-body"><div class="message-author">GLaDOS</div><div class="thinking-bubble" role="status"><span></span><span></span><span></span><em>Обмірковую відповідь…</em></div></div>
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
          <button class="send-button" type="submit" disabled={isSending || isInitializing || !draft.trim()} aria-label="Надіслати повідомлення">
            {#if isSending}<span class="send-spinner"></span>{:else}<span>↑</span>{/if}
          </button>
        </div>
      </form>
      <p class="chat-disclaimer">Відповіді надходять від налаштованого Ollama-сервісу та вибраної моделі.</p>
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
