import type { ChatSummary, ProxyNode } from '../engine/modEngine';

export type AppView = 'chats' | 'calls' | 'media' | 'customize' | 'rust-core';

export type ThemePreset = 'tgx-slate' | 'amoled' | 'cobalt' | 'light';

export type AnimationSpeed = '120hz' | 'balanced' | 'instant';

export type ChatDensity = 'compact' | 'comfortable';

export interface UserAccount {
  id: string;
  name: string;
  handle: string;
  phone: string;
  avatarUrl: string;
  bio: string;
}

export interface MessageMedia {
  kind: 'photo' | 'video';
  url: string;
  caption?: string;
  resolution: string;
  sizeLabel: string;
  durationSec?: number;
}

export interface MessageReaction {
  emoji: string;
  count: number;
  reacted: boolean;
}

export interface ChatMessage {
  id: string;
  chatId: string;
  sender: 'self' | 'peer';
  senderName: string;
  text: string;
  timestamp: string;
  read: boolean;
  edited?: boolean;
  replyToText?: string;
  replyToAuthor?: string;
  media?: MessageMedia;
  voiceDurationSec?: number;
  reactions: MessageReaction[];
}

export interface CallHistoryEntry {
  id: string;
  contactName: string;
  handle: string;
  avatarUrl?: string;
  initials: string;
  direction: 'outgoing' | 'incoming' | 'missed';
  kind: 'voice' | 'video';
  durationLabel: string;
  timestamp: string;
  proxyUsed: string;
}

export interface CustomizationSettings {
  theme: ThemePreset;
  accentColor: string;
  bubbleRadiusPx: number;
  animationSpeed: AnimationSpeed;
  density: ChatDensity;
  fontSizePx: 14 | 15 | 16;
  wallpaperPattern: boolean;
  turboMediaPrefetch: boolean;
  mediaQualityMode: 'balanced' | 'lossless' | 'data-saver';
  ghostMode: boolean;
  routeCallsThroughProxy: boolean;
  forceUdpOverTcp: boolean;
  stunLeakGuard: boolean;
}

export interface ActiveCallState {
  contactName: string;
  handle: string;
  avatarUrl?: string;
  initials: string;
  kind: 'voice' | 'video';
  startedAtMs: number;
  muted: boolean;
  speaker: boolean;
  videoEnabled: boolean;
  proxyNode: ProxyNode | null;
}

export type { ChatSummary, ProxyNode };
