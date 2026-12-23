export type Quality = 'GOOD' | 'UNCERTAIN' | 'BAD';

export interface TagState {
  value: number | boolean | null;
  quality: Quality;
  ts: number;
  clock_suspect: boolean;
  last_known?: boolean;
}

export interface AlarmInfo {
  name: string;
  priority: number;
  message: string;
  limit: number | null;
}

export interface TagInfo {
  path: string;
  area: string;
  type: string;
  unit: string | null;
  description: string | null;
  range: [number, number] | null;
  decimals: number | null;
  origin: 'source' | 'derived';
  simulated?: boolean;
  alarms: AlarmInfo[];
}

export type Lifecycle = 'NORMAL' | 'UNACK_ACTIVE' | 'ACK_ACTIVE' | 'UNACK_RTN';

export interface AlarmView {
  tag: string;
  alarm: string;
  priority: number;
  message: string;
  cause: string | null;
  consequence: string | null;
  operator_action: string | null;
  state: Lifecycle;
  active: boolean;
  unacknowledged: boolean;
  shelved_until: number | null;
  out_of_service: boolean;
  suppressed: boolean;
  annunciated: boolean;
  since: number | null;
}

export type HistoryItem =
  | { kind: 'value'; ts: number; value: number | null; quality: Quality; clock_suspect: boolean; carried: boolean }
  | { kind: 'gap'; from: number; to: number }
  | { kind: 'lapse'; ts: number };

export interface Bucket {
  start: number;
  avg: number | null;
  quality: Quality;
}

export interface Point {
  ts: number;
  value: number | null;
  quality?: Quality;
}

export interface Diagnostic {
  code: string;
  severity: 'error' | 'warning';
  location: { file: string; path: string; line: number; col: number; end_line: number; end_col: number };
  message: string;
  hint: string;
  requirement?: string;
  docs: string;
}

export interface DevStatus {
  generation: number;
  config: string;
  status: 'ok' | 'invalid' | 'refused';
  diagnostics: Diagnostic[];
  message: string | null;
}

export type CommandStateName = 'ISSUED' | 'DELIVERED' | 'EXECUTED' | 'CONFIRMED' | 'REJECTED' | 'FAILED' | 'EXPIRED';

export interface CommandDefinition {
  command: string;
  type: string;
  unit: string | null;
  description: string | null;
  requires_role: string;
  allowed: boolean;
  requires_confirm: boolean;
  cooldown_ms: number | null;
  limits: [number, number] | null;
  max_step: number | null;
  feedback_tag: string | null;
  feedback_timeout_ms: number | null;
  feedback_tolerance: number | null;
  ttl_ms: number;
  protection: string | null;
  rules: RuleDefinition[];
}

export interface RuleDefinition {
  rule: string;
  when: string | null;
  until: string | null;
  at: string | null;
  from: string | null;
  to: string | null;
  days: string[] | null;
  on_delay_ms: number;
  off_delay_ms: number;
  value: number | boolean;
  release: number | boolean | null;
  manual: boolean;
}

export interface ManualScope {
  scope: string;
  identity: string;
  role: string;
  reason: string | null;
  ts: number;
}

export interface CommandEvent {
  state: string;
  kind: string;
  reason: string | null;
  observed: number | boolean | null;
  detail: string | null;
  ts: number;
}

export interface CommandEntry {
  id: string;
  request_id: string;
  command: string;
  value: number | boolean | null;
  previous: number | boolean | null;
  issued_at: number;
  deadline: number;
  awaits_feedback: boolean;
  identity: string;
  role: string;
  confirmed: boolean;
  state: CommandStateName;
  final: boolean;
  reason: string | null;
  explanation: string | null;
  outcome_unknown: boolean;
  corrections: number;
  events: CommandEvent[];
}

export interface CommandsView {
  enabled: boolean;
  reason: string | null;
  definitions: CommandDefinition[];
  commands: CommandEntry[];
  attention?: string[];
  manual: ManualScope[];
  manual_allowed: boolean;
}

export interface CommandChoice {
  value: number | boolean;
  label: string;
}

export interface Words {
  true: string | null;
  false: string | null;
}

export type WidgetWidth = 'quarter' | 'third' | 'half' | 'two_thirds' | 'full';

export type Widget = { title: string | null; width: WidgetWidth } & (
  | { type: 'numeric'; tag: string }
  | { type: 'status'; tag: string; when_true: string | null; when_false: string | null }
  | { type: 'trend'; tags: string[]; span: string }
  | { type: 'alarm_panel'; areas: string[] }
  | { type: 'mimic'; mimic: string }
  | { type: 'faceplate'; area: string; widgets: Widget[] }
  | { type: 'command_button'; command: string; buttons: CommandChoice[] }
  | { type: 'setpoint'; command: string }
  | { type: 'heading'; text: string }
  | { type: 'text'; text: string }
);

export interface Dashboard {
  name: string;
  title: string | null;
  widgets: Widget[];
}

export type ServerMessage =
  | { type: 'hello'; protocol: number; now: number; mark: string }
  | { type: 'alive'; now: number; mark: string }
  | ({ type: 'dev' } & DevStatus)
  | {
      type: 'snapshot';
      now: number;
      tags: Record<string, TagState | null>;
      alarms?: AlarmView[];
      flood?: string[];
    }
  | { type: 'tag'; tag: string; state: TagState; coalesced: number }
  | { type: 'unknown'; tag: string; coalesced: number }
  | { type: 'alarm'; alarm: AlarmView; coalesced: number }
  | { type: 'flood'; area: string; in_flood: boolean; coalesced: number }
  | { type: 'error'; code: string; message: string; tags?: string[] };
