import { alarmKey, inOrder } from './display';
import { fetchPoints } from './history';
import { endedAt, knownSeries, knownStates, link, LOADING_LIMIT_MS, post, SILENCE_MS } from './link.svelte';
import { getInBackground, SESSION_ENDED, sessionEnded } from './session';
import { titles } from './titles.svelte';
import type { AlarmView, Dashboard, DevStatus, Point, ServerMessage, TagInfo, TagState } from './types';

export const WINDOW_MS = 10 * 60 * 1000;
const PROTOCOL = 1;
const SERVICE_RESTART = 1012;
const FIRST_RETRY_MS = 1000;
const READ_RETRY_MS = 2000;
const RESTART_RETRY_MS = 100;
const EXPECTED_RESTART_MS = 10_000;

export type Connection = 'connecting' | 'live' | 'applying' | 'reconnecting' | 'incompatible';

function numeric(state: TagState | null): number | null {
  if (!state || state.quality === 'BAD' || state.value === null) return null;
  return typeof state.value === 'boolean' ? (state.value ? 1 : 0) : state.value;
}

export class Live {
  site = $state('');
  simulation = $state(false);
  tags = $state<TagInfo[]>([]);
  byPath = $derived(new Map(this.tags.map((t) => [t.path, t])));
  dashboards = $state<Dashboard[]>([]);
  private receivedStates = $state<Record<string, TagState | null>>({});
  private receivedSeries = $state<Record<string, Point[]>>({});
  states = $derived(knownStates(this.receivedStates));
  series = $derived(knownSeries(this.receivedSeries));
  alarms = $state<Record<string, AlarmView>>({});
  flood = $state<string[]>([]);
  connection = $state<Connection>('connecting');
  problem = $state('');
  dashboardsProblem = $state('');
  now = $state(Date.now());
  dev = $state<DevStatus | null>(null);

  private socket: WebSocket | null = null;
  private retry = FIRST_RETRY_MS;
  private attempt = 0;
  private heardTick = performance.now();
  loading = $state(false);
  private heardAt: number | null = null;
  private endedAt: number | null = null;
  private clockOffset = Date.now() - performance.now();
  private announcedRestart: ReturnType<typeof setTimeout> | undefined;
  private restartExpectedUntil = 0;

  expectRestart(): void {
    this.restartExpectedUntil = Date.now() + EXPECTED_RESTART_MS;
  }

  async start(): Promise<void> {
    setInterval(() => {
      this.now = Date.now();
      this.dropWhenSilent();
    }, 1000);
    document.addEventListener('visibilitychange', () => this.dropWhenSilent());
    window.addEventListener('offline', () => this.drop());
    window.addEventListener('online', () => {
      if (link.blind) void this.reconnect(0);
    });
    if (await this.loadTags((path) => fetch(path, { signal: AbortSignal.timeout(LOADING_LIMIT_MS) }), this.attempt)) this.connect();
  }

  private async loadTags(get: (path: string) => Promise<Response>, attempt: number): Promise<boolean> {
    while (attempt === this.attempt) {
      try {
        const answer = await get('/api/v1/tags');
        if (answer.status === 401) {
          sessionEnded();
          return false;
        }
        if (!answer.ok) throw new Error(`tags: HTTP ${answer.status}`);
        const body = (await answer.json()) as { site: string; simulation: boolean; tags: TagInfo[] };
        const dashboards = await this.readDashboards(get);
        if (attempt !== this.attempt) return false;
        this.site = body.site;
        this.simulation = body.simulation;
        this.tags = inOrder(body.tags, (tag) => tag.path);
        this.dashboards = dashboards;
        titles.read(dashboards);
        this.dashboardsProblem = '';
        this.problem = '';
        return true;
      } catch (e) {
        if (attempt !== this.attempt) return false;
        this.problem = `Cannot reach the server (${String(e)}); retrying.`;
        await new Promise((r) => setTimeout(r, READ_RETRY_MS));
      }
    }
    return false;
  }

  private async readDashboards(get: (path: string) => Promise<Response>): Promise<Dashboard[]> {
    const answer = await get('/api/v1/dashboards');
    if (!answer.ok) throw new Error(`dashboards: HTTP ${answer.status}`);
    return inOrder(((await answer.json()) as { dashboards: Dashboard[] }).dashboards, (dashboard) => dashboard.name);
  }

  private async reloadDashboards(generation: number): Promise<void> {
    while (this.dev?.generation === generation) {
      try {
        const dashboards = await this.readDashboards(getInBackground);
        if (this.dev?.generation !== generation) return;
        this.dashboards = dashboards;
        titles.read(dashboards);
        this.dashboardsProblem = '';
        return;
      } catch (e) {
        this.dashboardsProblem = `Cannot read the dashboards (${String(e)}); retrying.`;
        await new Promise((r) => setTimeout(r, READ_RETRY_MS));
      }
    }
  }

  private connect(): void {
    const scheme = location.protocol === 'https:' ? 'wss' : 'ws';
    const socket = new WebSocket(`${scheme}://${location.host}/api/v1/ws`);
    this.socket?.close();
    this.socket = socket;
    this.loading = true;
    this.heardTick = performance.now();
    socket.onmessage = (event) => {
      if (this.socket !== socket || this.dropWhenSilent()) return;
      this.heardTick = performance.now();
      this.heardAt = Date.now();
      const message = JSON.parse(String(event.data)) as ServerMessage;
      if (message.type === 'hello' || message.type === 'alive') link.mark = message.mark;
      this.receive(message);
    };
    socket.onclose = (event) => {
      if (this.socket !== socket) return;
      if (event.code === SESSION_ENDED) {
        sessionEnded();
        return;
      }
      if (event.code === SERVICE_RESTART) this.awaitRestart();
      else this.drop();
    };
  }

  private awaitRestart(): void {
    this.socket = null;
    this.loading = false;
    this.endedAt ??= this.heardAt;
    this.connection = Date.now() < this.restartExpectedUntil ? 'applying' : 'reconnecting';
    this.announcedRestart ??= setTimeout(() => {
      this.connection = 'reconnecting';
      link.lose(this.heardAt);
    }, SILENCE_MS);
    void this.reconnect(RESTART_RETRY_MS);
  }

  private drop(): void {
    if (this.socket === null) return;
    this.release();
    this.connection = 'reconnecting';
    void this.reconnect(this.retry);
    this.retry = Math.min(this.retry * 2, 10000);
  }

  private release(): void {
    const socket = this.socket;
    this.socket = null;
    this.loading = false;
    this.endedAt ??= this.heardAt;
    socket?.close();
    this.endGrace();
    link.lose(this.heardAt);
  }

  private endGrace(): void {
    clearTimeout(this.announcedRestart);
    this.announcedRestart = undefined;
  }

  private dropWhenSilent(): boolean {
    const tick = performance.now();
    const offset = Date.now() - tick;
    const slept = Math.abs(offset - this.clockOffset) > SILENCE_MS;
    this.clockOffset = offset;
    if (this.socket === null || (!slept && tick - this.heardTick <= (this.loading ? LOADING_LIMIT_MS : SILENCE_MS))) return false;
    this.drop();
    return true;
  }

  private async reconnect(wait: number): Promise<void> {
    const attempt = ++this.attempt;
    await new Promise((r) => setTimeout(r, wait));
    if (await this.loadTags((path) => getInBackground(path, LOADING_LIMIT_MS), attempt)) this.connect();
  }

  private receive(message: ServerMessage): void {
    switch (message.type) {
      case 'dev': {
        const { type: _, ...status } = message;
        const swapped = this.dev !== null && this.dev.generation !== status.generation;
        this.dev = status;
        if (swapped) void this.reloadDashboards(status.generation);
        return;
      }
      case 'hello':
        if (message.protocol !== PROTOCOL) {
          this.connection = 'incompatible';
          this.problem = `The server speaks WebSocket protocol ${message.protocol}; this page speaks ${PROTOCOL}. Reload the page.`;
          this.release();
          return;
        }
        this.socket?.send(JSON.stringify({ type: 'subscribe', tags: this.tags.map((t) => t.path), alarms: true }));
        return;
      case 'snapshot':
        this.loading = false;
        if (this.endedAt !== null) this.receivedSeries = endedAt(this.receivedSeries, this.endedAt);
        this.receivedStates = message.tags;
        this.alarms = Object.fromEntries((message.alarms ?? []).map((a) => [alarmKey(a), a]));
        this.flood = message.flood ?? [];
        this.connection = 'live';
        this.endGrace();
        link.open();
        this.retry = FIRST_RETRY_MS;
        this.restartExpectedUntil = 0;
        void this.loadHistory(message.now, this.endedAt);
        this.endedAt = null;
        return;
      case 'tag':
        this.receivedStates[message.tag] = message.state;
        this.append(message.tag, { ts: message.state.ts, value: numeric(message.state) });
        return;
      case 'unknown':
        this.receivedStates[message.tag] = null;
        this.append(message.tag, { ts: Date.now(), value: null });
        return;
      case 'alarm':
        this.alarms[alarmKey(message.alarm)] = message.alarm;
        return;
      case 'flood':
        this.flood = message.in_flood
          ? [...new Set([...this.flood, message.area])]
          : this.flood.filter((a) => a !== message.area);
        return;
      case 'error':
        this.problem = `${message.code}: ${message.message}`;
        return;
    }
  }

  private append(tag: string, point: Point): void {
    const points = this.receivedSeries[tag] ?? [];
    const last = points[points.length - 1];
    if (last && point.ts <= last.ts) return;
    const start = Date.now() - WINDOW_MS;
    const kept = points.filter((p, i) => p.ts >= start || points[i + 1]?.ts >= start);
    this.receivedSeries[tag] = [...kept, point];
  }

  private async loadHistory(to: number, endedAt: number | null): Promise<void> {
    const from = to - WINDOW_MS;
    await Promise.all(
      this.tags.map(async (tag) => {
        const history = await fetchPoints(tag.path, from, to + 1, 'raw');
        const newest = history ? (history[history.length - 1]?.ts ?? 0) : to;
        const live = (this.receivedSeries[tag.path] ?? []).filter((p) => p.ts > newest && !(p.value === null && p.ts === endedAt));
        this.receivedSeries[tag.path] = [...(history ?? []), ...live];
      }),
    );
  }

  async act(alarm: AlarmView, action: 'acknowledge'): Promise<boolean> {
    if (link.blind) return false;
    const path = `/api/v1/alarms/${encodeURIComponent(alarm.tag)}/${encodeURIComponent(alarm.alarm)}/${action}`;
    try {
      const answer = await post(path, {});
      const body = await answer.json();
      if (answer.ok) {
        this.alarms[alarmKey(body.alarm)] = body.alarm as AlarmView;
        this.problem = '';
        return true;
      }
      this.problem = `Could not ${action} ${alarm.tag} ${alarm.alarm}: ${body.error?.message ?? answer.status}`;
    } catch (e) {
      this.problem = `No answer came for ${action} ${alarm.tag} ${alarm.alarm}: it is not known whether the server recorded it.`;
    }
    return false;
  }
}
