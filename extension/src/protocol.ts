/** What the extension and its panel tell each other. The extension keeps the state, the panel only draws it. */

export type ChangeState = 'open' | 'accepted' | 'rejected';

export interface ShownChange {
  file: string;
  added: number;
  removed: number;
  state: ChangeState;
}

export interface ShownStep {
  text: string;
  state: 'doing' | 'good' | 'bad' | 'plain';
  /** What the model said about its repair. */
  said?: string;
  change?: ShownChange & { id: number };
}

/** The small agent at work. */
export interface ShownFix {
  /** First it asks if the command may run. In `review`, a change waits for the member. */
  stage: 'ask' | 'working' | 'review' | 'passed' | 'ended';
  command: string;
  folder: string;
  /** Why the command must be changed. */
  problem: string;
  /** The command that installs what is missing. Empty: nothing is. */
  install: string;
  /** Folders with tests, if there are several. */
  others: string[];
  /** This is probably not the folder of a project. */
  wrongFolder: boolean;
  /** How many files VS Code saves before the tests run. */
  unsaved: number;
  /** How many questions it uses at most. */
  most: number;
  steps: ShownStep[];
  /** How it ended. */
  note: string;
  /** Accepted changes can be undone together. */
  undo: boolean;
}

export interface ShownMessage {
  id: number;
  question: string;
  /** What was sent with the question. */
  sent: string;
  answer: string;
  state: 'waiting' | 'thinking' | 'writing' | 'done' | 'stopped' | 'failed';
  /** Why there is no answer, or what to know about it. */
  note: string;
  model: string;
  changes?: (ShownChange & { id: number })[];
  /** The answer has code that doesn't belong in the open file. */
  newCode?: boolean;
  fix?: ShownFix;
}

export type View = 'start' | 'browser' | 'terms' | 'offer' | 'warning' | 'main' | 'report';

/** When to share: while nobody uses this computer, or always. */
export type SharingMode = 'idle' | 'always';

/** What the program says about itself. The fields are explained in crates/agent/src/control.rs. */
export interface AgentState {
  state: 'checking' | 'testing' | 'waiting' | 'downloading' | 'loading' | 'ready' | 'paused' | 'problem' | 'off';
  mode: SharingMode;
  /** Why it is paused. */
  pause: 'asked' | 'card_in_use' | 'hot' | 'battery' | 'in_use' | 'unknown' | null;
  message: string;
  model: { name: string; part: number; parts: number } | null;
  download: { done_mb: number; total_mb: number } | null;
  questions: number;
  connected: number;
  /** The owner needs the internet, so it sends slowly. Programs without this don't know `leave`. */
  slowed?: boolean;
  /** The system keeps the sharing program away from the member's files. */
  locked: boolean;
}

export interface ShownSharing {
  /** The name of the graphics card. */
  card: string | null;
  /** Members can't share yet. Only a test on one's own computer can. */
  soon: boolean;
  /** This computer has a card and a system that can share. */
  possible: boolean;
  state: AgentState['state'] | 'starting' | 'stopping';
  /** More about the state, or what went wrong. */
  message: string;
  mode: SharingMode;
  pause: AgentState['pause'];
  model: AgentState['model'];
  download: AgentState['download'];
  /** The system keeps the sharing program away from the member's files. */
  locked: boolean;
  /** Questions that this computer works on now. */
  questions: number;
  /** Other computers of the group that it is connected to. */
  connected: number;
}

/** "Report a problem". */
export interface ShownReport {
  /** Exactly what is added to the member's words, if they allow it. */
  details: string;
  stage: 'writing' | 'sending' | 'sent';
}

export interface PanelState {
  view: View;
  /** vorqify-server runs on this computer, for a test. */
  test: boolean;
  report: ShownReport | null;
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
  /** What the member's computers have earned. Null when we don't know. */
  earned: Earned | null;
  sharing: ShownSharing;
  /** The member allows us to improve the model with their questions and code. Null when we don't know. */
  improveModel: boolean | null;
}

export type ToPanel = { type: 'state'; state: PanelState } | { type: 'draft'; text: string }
  /** Files and folders for what is typed after @. */
  | { type: 'files'; typed: string; names: string[] };

export type FromPanel =
  | { type: 'ready' }
  | { type: 'website'; page: 'register' | 'login' }
  | { type: 'cancelLogin' }
  | { type: 'code'; code: string }
  | { type: 'terms' }
  | { type: 'termsDone' }
  | { type: 'offered' }
  | { type: 'share' }
  | { type: 'stopSharing' }
  | { type: 'pauseSharing'; pause: boolean }
  | { type: 'sharingMode'; mode: SharingMode }
  | { type: 'agreed' }
  | { type: 'improveModel'; allow: boolean }
  | { type: 'tab'; tab: 'ask' | 'share' }
  | { type: 'ask'; text: string }
  | { type: 'files'; typed: string }
  | { type: 'stop' }
  | { type: 'sendFile'; send: boolean }
  | { type: 'review'; id: number }
  | { type: 'accept'; id: number }
  | { type: 'reject'; id: number }
  | { type: 'newFile'; id: number }
  | { type: 'fix' }
  | { type: 'runTests'; id: number; command: string }
  | { type: 'cancelFix'; id: number }
  | { type: 'undoFix'; id: number }
  | { type: 'output' }
  | { type: 'openFolder' }
  | { type: 'report' }
  | { type: 'sendReport'; text: string; details: boolean }
  | { type: 'closeReport' };

/** What the member's computers have done. */
export interface Earned {
  /** All that were ever earned. */
  credits: number;
  /** What is left of them. */
  left: number;
  /** Earned, but these computers have not passed the checks yet. */
  waiting: number;
  /** Not counted, because a computer has failed the checks. */
  refused: number;
  /** The rules can still change. */
  trial: boolean;
  /** Whether they pay for questions after the free ones. */
  pay: boolean;
  /** When it is busy, because these computers did enough for others in the last days. */
  goes_first: boolean;
  /** For other members. */
  answers: number;
  tokens: number;
  /** For the member's own questions, which earn nothing. */
  own_answers: number;
  own_tokens: number;
}
