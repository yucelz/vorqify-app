/** What the extension and its panel tell each other. The extension keeps the state, the panel only draws it. */

export type ChangeState = 'open' | 'accepted' | 'rejected';

export interface ShownChange {
  file: string;
  added: number;
  removed: number;
  state: ChangeState;
}

export interface ShownMessage {
  id: number;
  question: string;
  /** What was sent with the question. */
  sent: string;
  answer: string;
  state: 'waiting' | 'writing' | 'done' | 'stopped' | 'failed';
  /** Why there is no answer, or what to know about it. */
  note: string;
  model: string;
  change?: ShownChange;
  /** The answer has code that doesn't belong in the open file. */
  newCode?: boolean;
}

export type View = 'start' | 'browser' | 'terms' | 'offer' | 'warning' | 'main';

export interface PanelState {
  view: View;
  tab: 'ask' | 'share';
  email: string;
  /** Something went wrong, or needs to be known. */
  notice: string;
  /** Waiting for vorqify-server. */
  loggingIn: boolean;
  messages: ShownMessage[];
  busy: boolean;
  /** The file that goes with the next question. */
  file: { name: string; lines: string; sent: boolean; blocked: string } | null;
  /** Free questions left today. Null when we don't know. */
  left: { questions: number; limit: number; resetsAt: string } | null;
}

export type ToPanel = { type: 'state'; state: PanelState } | { type: 'draft'; text: string };

export type FromPanel =
  | { type: 'ready' }
  | { type: 'website'; page: 'register' | 'login' }
  | { type: 'cancelLogin' }
  | { type: 'code'; code: string }
  | { type: 'terms' }
  | { type: 'termsDone' }
  | { type: 'offered' }
  | { type: 'agreed' }
  | { type: 'tab'; tab: 'ask' | 'share' }
  | { type: 'ask'; text: string }
  | { type: 'stop' }
  | { type: 'sendFile'; send: boolean }
  | { type: 'review'; id: number }
  | { type: 'accept'; id: number }
  | { type: 'reject'; id: number }
  | { type: 'newFile'; id: number };
