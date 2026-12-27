<script lang="ts">
  import { onMount } from 'svelte'
  import {
    getCompanionStatus,
    setCompanionState,
    type CompanionState,
    type CompanionStatus,
  } from './services/companion'

  let activeNav = $state('Огляд')
  let provider = $state('Ollama локально')
  let notice = $state('')
  let companionStatus = $state<CompanionStatus | null>(null)
  let statusError = $state('')
  let statusLoading = $state(true)
  let updatingState = $state<CompanionState | null>(null)

  const developmentStates: CompanionState[] = ['idle', 'listening', 'thinking', 'speaking']
  const stateLabels: Record<CompanionState, string> = {
    idle: 'Очікує',
    listening: 'Слухає',
    thinking: 'Обмірковує',
    speaking: 'Говорить',
    error: 'Помилка',
  }

  const navigation = [
    { label: 'Огляд', icon: '◫' },
    { label: 'Розмови', icon: '◌' },
    { label: 'Пам’ять', icon: '▤' },
    { label: 'Інтеграції', icon: '⌘' },
    { label: 'Налаштування', icon: '⚙' },
  ]

  const modules = [
    { name: 'AI-ядро', detail: 'Ollama · хмарні API', icon: '✳', tone: 'violet' },
    { name: 'Зір', detail: 'Знімок екрана · контекст', icon: '◎', tone: 'blue' },
    { name: 'Аудіо', detail: 'Мовлення · розпізнавання', icon: '◖', tone: 'orange' },
    { name: 'Система', detail: 'Windows · автоматизація', icon: '⌘', tone: 'green' },
  ]

  onMount(() => {
    void refreshCompanionStatus()
  })

  async function refreshCompanionStatus() {
    statusLoading = true
    statusError = ''
    try {
      companionStatus = await getCompanionStatus()
    } catch (error) {
      statusError = error instanceof Error ? error.message : String(error)
    } finally {
      statusLoading = false
    }
  }

  async function changeCompanionState(state: CompanionState) {
    updatingState = state
    statusError = ''
    try {
      companionStatus = await setCompanionState(state)
    } catch (error) {
      statusError = error instanceof Error ? error.message : String(error)
    } finally {
      updatingState = null
    }
  }

  function startConversation() {
    notice = 'Чат готовий до підключення AI-провайдера.'
  }
</script>

<svelte:head>
  <title>GLaDOS Desktop — персональний AI</title>
  <meta name="description" content="Локальний AI-асистент для Windows на Rust і Tauri." />
</svelte:head>

<div class="shell">
  <aside class="sidebar">
    <a class="brand" href="#overview" aria-label="GLaDOS Desktop — огляд">
      <span class="brand-mark">G</span>
      <span class="brand-copy"><strong>GLaDOS</strong><small>DESKTOP</small></span>
      <span class="brand-status" title="Система готова"></span>
    </a>

    <div class="workspace-label">РОБОЧИЙ ПРОСТІР</div>
    <nav aria-label="Головна навігація">
      {#each navigation as item}
        <button class={activeNav === item.label ? 'nav-item active' : 'nav-item'} onclick={() => (activeNav = item.label)}>
          <span class="nav-icon">{item.icon}</span>
          <span>{item.label}</span>
          {#if item.label === 'Розмови'}<span class="nav-count">0</span>{/if}
        </button>
      {/each}
    </nav>

    <div class="sidebar-bottom">
      <div class="connection-card">
        <span class="connection-dot"></span>
        <div><strong>Усе працює</strong><small>Локальний режим</small></div>
        <span class="connection-arrow">↗</span>
      </div>
      <div class="profile">
        <div class="avatar">A</div>
        <div class="profile-copy"><strong>Локальний профіль</strong><small>Особистий простір</small></div>
        <span class="profile-menu">···</span>
      </div>
    </div>
  </aside>

  <main id="overview" class="main-content">
    <header class="topbar">
      <div class="breadcrumbs"><span>Робочий простір</span><span class="crumb-divider">/</span><strong>{activeNav}</strong></div>
      <div class="topbar-actions"><span class="system-status"><i class={companionStatus ? 'connected' : 'disconnected'}></i> {companionStatus ? 'Компаньйон активний' : statusLoading ? 'Підключення…' : 'Немає з’єднання'}</span><button class="icon-button" aria-label="Сповіщення">♧<span></span></button></div>
    </header>

    <div class="page-content">
      <section class="welcome-row">
        <div>
          <div class="eyebrow"><span></span> ВАШ ПЕРСОНАЛЬНИЙ AI</div>
          <h1>Вітаю, операторе<span>.</span></h1>
          <p class="welcome-subtitle">GLaDOS готова допомогти. З чого почнемо сьогодні?</p>
        </div>
        <button class="primary-button" onclick={startConversation}><span>＋</span> Нова розмова</button>
      </section>

      <section class="companion-status-panel" aria-label="Стан компаньйона">
        <div class="companion-identity">
          <div class="companion-avatar"><span class={companionStatus ? 'online' : ''}></span>G</div>
          <div><h2>GLaDOS</h2><p>{companionStatus?.activePersonality.name ?? (statusLoading ? 'Завантаження особистості…' : 'Особистість недоступна')}</p></div>
        </div>
        <div class="companion-current-state">
          <span class={`state-indicator ${companionStatus ? 'online' : ''} ${companionStatus?.state === 'error' ? 'error' : ''}`}></span>
          <div><small>ПОТОЧНИЙ СТАН</small><strong>{companionStatus ? stateLabels[companionStatus.state] : statusLoading ? 'Підключення…' : 'Недоступний'}</strong></div>
        </div>
        <div class="state-test-controls" aria-label="Тестові стани розробки">
          <span>DEV</span>
          {#each developmentStates as state}
            <button
              class={companionStatus?.state === state ? 'chosen' : ''}
              disabled={statusLoading || updatingState !== null || companionStatus?.state === state}
              onclick={() => changeCompanionState(state)}
            >{updatingState === state ? '…' : stateLabels[state]}</button>
          {/each}
        </div>
        {#if statusError}<p class="companion-error" role="alert">{statusError}</p>{/if}
      </section>

      {#if notice}<div class="notice" role="status">{notice}<button aria-label="Закрити" onclick={() => (notice = '')}>×</button></div>{/if}

      <section class="hero-card">
        <div class="hero-glow"></div>
        <div class="hero-copy">
          <div class="hero-label"><span class="sparkle">✳</span> GLaDOS CORE <span class="live-pill"><i></i> ONLINE</span></div>
          <h2>Ваш інтелект.<br />Ваші правила.</h2>
          <p>Приватний AI-помічник, який працює на вашому пристрої. Без зайвих обмежень і передачі даних.</p>
          <button class="hero-button" onclick={startConversation}>Почати розмову <span>→</span></button>
        </div>
        <div class="orb-wrap" aria-hidden="true"><div class="orb-ring ring-one"></div><div class="orb-ring ring-two"></div><div class="orb-core"><span>G</span></div><div class="orb-star star-one">✦</div><div class="orb-star star-two">✧</div></div>
        <div class="hero-footer"><span><i></i> Приватність передусім</span><span>СЕРЕДОВИЩЕ ЗАХИЩЕНО</span></div>
      </section>

      <section class="section-heading"><div><h2>Стан системи</h2><p>Усі модулі на одному екрані</p></div><button class="text-button" onclick={() => (notice = 'Стан модулів оновлено.')}>Оновити <span>↻</span></button></section>
      <div class="module-grid">
        {#each modules as module}
          <article class="module-card">
            <div class="module-top"><div class="module-icon {module.tone}">{module.icon}</div><span class="module-state"><i></i> Готово</span></div>
            <h3>{module.name}</h3><p>{module.detail}</p>
          </article>
        {/each}
      </div>

      <section class="bottom-grid">
        <article class="panel model-panel">
          <div class="panel-heading"><div><h2>AI-провайдер</h2><p>Оберіть, де працюватиме модель</p></div><span class="panel-icon">✳</span></div>
          <label class="select-label" for="provider">АКТИВНЕ СЕРЕДОВИЩЕ</label>
          <div class="select-wrap"><select id="provider" bind:value={provider}><option>Ollama локально</option><option>Хмарний API</option></select><span>⌄</span></div>
          <div class="provider-foot"><span><i></i> {provider === 'Ollama локально' ? 'Дані залишаються на пристрої' : 'Потрібен ключ API'}</span><button class="subtle-button" onclick={() => (activeNav = 'Налаштування')}>Налаштувати <span>→</span></button></div>
        </article>
        <article class="panel activity-panel">
          <div class="panel-heading"><div><h2>Остання активність</h2><p>Ваш простір, ваш темп</p></div><span class="panel-icon activity-icon">◷</span></div>
          <div class="empty-activity"><span class="empty-icon">◌</span><div><strong>Тут поки тихо</strong><p>Почніть розмову, і вона з’явиться тут.</p></div></div>
        </article>
      </section>

      <footer class="footer"><span>GLaDOS Desktop <span class="footer-dot">·</span> v0.1.0</span><span>Створено з турботою про приватність <b>✳</b></span></footer>
    </div>
  </main>
</div>
