import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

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

export interface OllamaModel {
  name: string
  size: number
  digest: string
  modifiedAt: string
  details: Record<string, unknown> | null
}

export interface OllamaModelStatus {
  endpoint: string
  activeModel: string
  models: OllamaModel[]
}

export interface StreamChunkEvent {
  requestId: string
  content: string
}

export type AudioState = 'idle' | 'listening' | 'processing' | 'speaking' | 'error'

export type TtsBackend = 'auto' | 'kokoro' | 'tera_tts' | 'piper'

export interface AudioSettings {
  autoTts: boolean
  volume: number
  ttsBackend?: TtsBackend
  speakingRate?: number
  pauseMs?: number
  expressiveness?: number
  stability?: number
  subtleSynth?: number
}

export interface AudioStatus {
  state: AudioState
  settings: AudioSettings
  sttAvailable: boolean
  ttsAvailable: boolean
  kokoroAvailable: boolean
  terattsAvailable: boolean
  piperAvailable: boolean
  activeTtsBackend: string
  sttMessage: string
  ttsMessage: string
  terattsMessage: string
  lastError: { code: string; message: string } | null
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

export async function sendMessage(
  message: string,
  requestId: string,
  onChunk: (content: string) => void,
): Promise<ConversationMessage> {
  const unlisten = await listen<StreamChunkEvent>('glados://chat-stream-chunk', (event) => {
    if (event.payload.requestId === requestId) onChunk(event.payload.content)
  })
  try {
    return await invoke<ConversationMessage>('send_message', { message, requestId })
  } catch (error) {
    throw decodeConversationError(error)
  } finally {
    unlisten()
  }
}

export function stopGeneration(requestId: string): Promise<boolean> {
  return invoke<boolean>('stop_generation', { requestId })
}

export function getOllamaModels(): Promise<OllamaModelStatus> {
  return invoke<OllamaModelStatus>('get_ollama_models')
}

export async function setActiveModel(model: string): Promise<OllamaModelStatus> {
  try {
    return await invoke<OllamaModelStatus>('set_active_model', { model })
  } catch (error) {
    throw decodeConversationError(error)
  }
}

export function getAudioStatus(): Promise<AudioStatus> {
  return invoke<AudioStatus>('get_audio_status')
}

export async function setAudioSettings(settings: AudioSettings): Promise<AudioStatus> {
  try {
    return await invoke<AudioStatus>('set_audio_settings', {
      autoTts: settings.autoTts,
      volume: settings.volume,
      ttsBackend: settings.ttsBackend,
      speakingRate: settings.speakingRate,
      pauseMs: settings.pauseMs,
      expressiveness: settings.expressiveness,
      stability: settings.stability,
      subtleSynth: settings.subtleSynth,
    })
  } catch (error) {
    throw decodeConversationError(error)
  }
}

export async function startVoiceRecording(): Promise<AudioStatus> {
  try {
    return await invoke<AudioStatus>('start_voice_recording')
  } catch (error) {
    throw decodeConversationError(error)
  }
}

export async function finishVoiceRecording(): Promise<string> {
  try {
    return await invoke<string>('finish_voice_recording')
  } catch (error) {
    throw decodeConversationError(error)
  }
}

export async function cancelVoiceInput(): Promise<AudioStatus> {
  try {
    return await invoke<AudioStatus>('cancel_voice_input')
  } catch (error) {
    throw decodeConversationError(error)
  }
}

export async function stopSpeaking(): Promise<AudioStatus> {
  try {
    return await invoke<AudioStatus>('stop_speaking')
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
