import { invoke } from '@tauri-apps/api/core'

export type CompanionState = 'idle' | 'listening' | 'thinking' | 'speaking' | 'error'

export interface PersonalityProfile {
  id: string
  name: string
  description: string
  systemPrompt: string
}

export interface CompanionStatus {
  state: CompanionState
  activePersonality: PersonalityProfile
  lastActivityTimestampMs: number | null
}

export interface ConversationMessage {
  role: 'user' | 'assistant'
  content: string
}

export class ConversationClientError extends Error {
  readonly code: string

  constructor(
    code: string,
    message: string,
  ) {
    super(message)
    this.code = code
    this.name = 'ConversationClientError'
  }
}

export function getCompanionStatus(): Promise<CompanionStatus> {
  return invoke<CompanionStatus>('get_companion_status')
}

export function setCompanionState(state: CompanionState): Promise<CompanionStatus> {
  return invoke<CompanionStatus>('set_companion_state', { state })
}

export function setPersonality(personality: PersonalityProfile): Promise<CompanionStatus> {
  return invoke<CompanionStatus>('set_personality', { personality })
}

export function getConversationHistory(): Promise<ConversationMessage[]> {
  return invoke<ConversationMessage[]>('get_conversation_history')
}

export function clearConversation(): Promise<void> {
  return invoke<void>('clear_conversation')
}

export async function sendMessage(message: string): Promise<ConversationMessage> {
  try {
    return await invoke<ConversationMessage>('send_message', { message })
  } catch (error) {
    throw decodeConversationError(error)
  }
}

function decodeConversationError(error: unknown): ConversationClientError {
  let payload: unknown = error
  if (typeof payload === 'string') {
    try {
      payload = JSON.parse(payload)
    } catch {
      return new ConversationClientError('unknown', String(payload))
    }
  }

  if (typeof payload === 'object' && payload !== null) {
    const details = payload as { code?: unknown; message?: unknown }
    if (typeof details.message === 'string') {
      return new ConversationClientError(
        typeof details.code === 'string' ? details.code : 'unknown',
        details.message,
      )
    }
  }

  return new ConversationClientError('unknown', String(payload))
}
