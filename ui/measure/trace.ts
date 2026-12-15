import type { Browser, Page } from '@playwright/test';

interface TraceEvent {
  name: string;
  ph: string;
  ts: number;
  dur?: number;
  pid: number;
  tid: number;
  args?: { name?: string };
}

export interface MainThreadWork {
  scripting_ms_per_frame: number;
  style_layout_ms_per_frame: number;
  paint_ms_per_frame: number;
  layouts_per_frame: number;
  forced_layouts_per_frame: number;
  busiest: Record<string, number>;
}

const SCRIPTING = /^(FunctionCall|EvaluateScript|EventDispatch|TimerFire|FireAnimationFrame|RunMicrotasks|v8\.|V8\.|MinorGC|MajorGC|GCEvent|BlinkGC)/;
const STYLE_LAYOUT = /^(UpdateLayoutTree|Layout|RecalculateStyles|ScheduleStyleRecalculation|InvalidateLayout|HitTest)$/;
const PAINT = /^(PrePaint|Paint|Layerize|UpdateLayer|Commit|PaintImage|RasterTask|CompositeLayers)$/;

export const tracing = process.env.IRON_MEASURE_TRACE === '1';

export async function traced(browser: Browser, page: Page, run: () => Promise<void>): Promise<TraceEvent[] | null> {
  if (!tracing) {
    await run();
    return null;
  }
  await browser.startTracing(page, { categories: ['devtools.timeline', 'toplevel'] });
  await run();
  const buffer = await browser.stopTracing();
  return (JSON.parse(buffer.toString('utf8')) as { traceEvents: TraceEvent[] }).traceEvents;
}

function mainThread(events: TraceEvent[]): { pid: number; tid: number } {
  const mains = events.filter((e) => e.ph === 'M' && e.name === 'thread_name' && e.args?.name === 'CrRendererMain');
  const busy = (pid: number, tid: number) =>
    events.filter((e) => e.pid === pid && e.tid === tid && e.ph === 'X').reduce((sum, e) => sum + (e.dur ?? 0), 0);
  const best = mains.map((m) => ({ pid: m.pid, tid: m.tid, busy: busy(m.pid, m.tid) })).sort((a, b) => b.busy - a.busy)[0];
  if (!best) throw new Error('the trace has no renderer main thread');
  return best;
}

interface Walked {
  self: Map<string, number>;
  layouts: number;
  forcedLayouts: number;
}

function walk(events: TraceEvent[]): Walked {
  const spans = events.filter((e) => e.ph === 'X' && e.dur !== undefined).sort((a, b) => a.ts - b.ts || (b.dur ?? 0) - (a.dur ?? 0));
  const walked: Walked = { self: new Map(), layouts: 0, forcedLayouts: 0 };
  const stack: { name: string; end: number }[] = [];
  const add = (name: string, us: number) => walked.self.set(name, (walked.self.get(name) ?? 0) + us);
  for (const span of spans) {
    while (stack.length && stack[stack.length - 1].end <= span.ts) stack.pop();
    const parent = stack[stack.length - 1];
    if (parent) add(parent.name, -(span.dur ?? 0));
    add(span.name, span.dur ?? 0);
    if (span.name === 'Layout') {
      walked.layouts += 1;
      if (stack.some((s) => SCRIPTING.test(s.name))) walked.forcedLayouts += 1;
    }
    stack.push({ name: span.name, end: span.ts + (span.dur ?? 0) });
  }
  return walked;
}

export function mainThreadWork(trace: TraceEvent[] | null, frames: number): MainThreadWork | Record<string, never> {
  if (!trace) return {};
  const { pid, tid } = mainThread(trace);
  const { self, layouts, forcedLayouts } = walk(trace.filter((e) => e.pid === pid && e.tid === tid));
  const perFrame = (pattern: RegExp) =>
    Number(([...self].filter(([name]) => pattern.test(name)).reduce((sum, [, us]) => sum + us, 0) / 1000 / frames).toFixed(2));
  const busiest = Object.fromEntries(
    [...self]
      .sort((a, b) => b[1] - a[1])
      .slice(0, 8)
      .map(([name, us]) => [name, Number((us / 1000 / frames).toFixed(2))]),
  );
  return {
    scripting_ms_per_frame: perFrame(SCRIPTING),
    style_layout_ms_per_frame: perFrame(STYLE_LAYOUT),
    paint_ms_per_frame: perFrame(PAINT),
    layouts_per_frame: Number((layouts / frames).toFixed(2)),
    forced_layouts_per_frame: Number((forcedLayouts / frames).toFixed(2)),
    busiest,
  };
}
