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

export function getCompanionStatus(): Promise<CompanionStatus> {
  return invoke<CompanionStatus>('get_companion_status')
}

export function setCompanionState(state: CompanionState): Promise<CompanionStatus> {
  return invoke<CompanionStatus>('set_companion_state', { state })
}

export function setPersonality(personality: PersonalityProfile): Promise<CompanionStatus> {
  return invoke<CompanionStatus>('set_personality', { personality })
}
