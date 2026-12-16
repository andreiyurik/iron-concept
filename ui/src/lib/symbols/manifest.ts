export type Category = 'rotating' | 'valves' | 'vessels' | 'process' | 'conveying' | 'instruments' | 'piping';
export type Direction = 'north' | 'east' | 'south' | 'west';
export type TagKind = 'bool' | 'numeric' | 'command';

export interface Port {
  name: string;
  x: number;
  y: number;
  direction: Direction;
}

export interface SlotPart {
  part: string;
  attributes: Readonly<Record<string, string>>;
}

export interface Slot {
  name: string;
  label: string;
  kind: TagKind;
  optional: boolean;
  parts: readonly SlotPart[];
}

export interface SymbolSpec {
  id: string;
  category: Category;
  name: string;
  short?: string;
  keywords: readonly string[];
  size: { width: number; height: number };
  ports: readonly Port[];
  slots: readonly Slot[];
  texts: readonly string[];
}

export const DESIGN_MODULE = 10;

export const CATEGORIES: Readonly<Record<Category, string>> = {
  rotating: 'Rotating equipment',
  valves: 'Valves and dampers',
  vessels: 'Vessels',
  process: 'Heat and process',
  conveying: 'Conveying and electrical',
  instruments: 'Instruments and indicators',
  piping: 'Piping',
};

const ON_OFF = { 'data-iron-class-true': 'state-on', 'data-iron-class-false': 'state-off' };

function state(label: string): Slot {
  return { name: 'state', label, kind: 'bool', optional: false, parts: [{ part: 'body', attributes: ON_OFF }] };
}

const fault: Slot = {
  name: 'fault',
  label: 'Fault',
  kind: 'bool',
  optional: true,
  parts: [{ part: 'fault', attributes: { 'data-iron-visible-true': '', 'data-iron-class-true': 'fill-red-500' } }],
};

function level(optional: boolean): Slot {
  return {
    name: 'level',
    label: 'Level',
    kind: 'numeric',
    optional,
    parts: [{ part: 'level', attributes: { 'data-iron-fill': 'vertical', 'data-iron-range': '[0, 100]' } }],
  };
}

function port(name: string, x: number, y: number, direction: Direction): Port {
  return { name, x, y, direction };
}

const square = { width: 60, height: 60 };
const inline = [port('inlet', 0, 30, 'west'), port('outlet', 60, 30, 'east')];
const vertical = (height: number) => [port('top', 30, 0, 'north'), port('bottom', 30, height, 'south')];

function machine(id: string, name: string, keywords: string[], ports: Port[], running = 'Running'): SymbolSpec {
  return { id, category: 'rotating', name, keywords, size: square, ports, slots: [state(running), fault], texts: [] };
}

function valve(id: string, name: string, keywords: string[], ports: Port[] = inline): SymbolSpec {
  return { id, category: 'valves', name, keywords, size: square, ports, slots: [state('Open'), fault], texts: [] };
}

function vessel(id: string, name: string, keywords: string[], size: SymbolSpec['size'], ports: Port[]): SymbolSpec {
  return { id, category: 'vessels', name, keywords, size, ports, slots: [level(true)], texts: [] };
}

function bubble(id: string, name: string, keywords: string[]): SymbolSpec {
  return {
    id,
    category: 'instruments',
    name,
    keywords: ['instrument', 'bubble', 'balloon', 'tag', 'TI', 'PI', 'FI', 'LI', 'TT', 'PT', 'FT', 'LT', ...keywords],
    size: square,
    ports: [],
    slots: [],
    texts: ['code', 'loop'],
  };
}

function alarm(priority: number, shape: string): SymbolSpec {
  return {
    id: `alarm-p${priority}`,
    category: 'instruments',
    name: `Alarm indicator P${priority}`,
    keywords: ['alarm', 'priority', `P${priority}`, shape, 'indicator', 'ISA-18.2'],
    size: { width: 30, height: 30 },
    ports: [],
    slots: [{ name: 'active', label: 'Alarm active', kind: 'bool', optional: false, parts: [{ part: 'mark', attributes: { 'data-iron-visible-true': '' } }] }],
    texts: [],
  };
}

function pipe(id: string, name: string, keywords: string[], size: SymbolSpec['size'], ports: Port[], slots: Slot[] = []): SymbolSpec {
  return { id, category: 'piping', name, keywords: ['pipe', 'line', ...keywords], size, ports, slots, texts: [] };
}

const SHORT_NAMES: Readonly<Record<string, string>> = {
  'pump-positive-displacement': 'PD pump',
  agitator: 'Agitator',
  'valve-motorized': 'Motor valve',
  basin: 'Basin',
  filter: 'Filter',
  cyclone: 'Cyclone',
  breaker: 'Breaker',
  vfd: 'VFD',
  'instrument-field': 'Field instrument',
  'instrument-panel': 'Room instrument',
  'instrument-local': 'Panel instrument',
  'instrument-shared': 'Shared instrument',
  'auto-manual': 'Auto / manual',
  'flow-arrow': 'Flow arrow',
};

const DEFINED: readonly SymbolSpec[] = [
  machine('pump-centrifugal', 'Centrifugal pump', ['pump', 'centrifugal', 'P', 'motor pump', 'end suction'], [port('suction', 0, 30, 'west'), port('discharge', 60, 10, 'east')]),
  machine('pump-positive-displacement', 'Positive-displacement pump', ['pump', 'positive displacement', 'PD', 'gear', 'dosing', 'metering', 'lobe'], inline),
  machine('fan', 'Fan / blower', ['fan', 'blower', 'ventilator', 'exhaust', 'supply air', 'AHU'], inline),
  machine('compressor', 'Compressor', ['compressor', 'air', 'gas', 'K'], inline),
  machine('motor', 'Motor', ['motor', 'M', 'drive', 'electric motor'], []),
  machine('agitator', 'Agitator / mixer', ['agitator', 'mixer', 'stirrer', 'impeller'], []),

  valve('valve-gate', 'On-off valve', ['valve', 'gate', 'on-off', 'XV', 'isolation', 'shut-off', 'solenoid', 'manual']),
  valve('valve-control', 'Control valve', ['valve', 'control', 'CV', 'FCV', 'PCV', 'LCV', 'TCV', 'modulating', 'actuator', 'diaphragm']),
  valve('valve-motorized', 'Motor-operated valve', ['valve', 'MOV', 'motorized', 'motor-operated', 'actuated', 'electric actuator']),
  valve('valve-ball', 'Ball valve', ['valve', 'ball', 'quarter-turn']),
  valve('valve-butterfly', 'Butterfly valve', ['valve', 'butterfly', 'disc', 'quarter-turn']),
  {
    id: 'valve-check',
    category: 'valves',
    name: 'Check valve',
    keywords: ['valve', 'check', 'non-return', 'NRV', 'backflow'],
    size: square,
    ports: inline,
    slots: [],
    texts: [],
  },
  valve('valve-three-way', 'Three-way valve', ['valve', 'three-way', '3-way', 'diverter', 'mixing'], [...inline, port('branch', 30, 60, 'south')]),
  valve('valve-relief', 'Relief valve', ['valve', 'relief', 'safety', 'PSV', 'PRV', 'pressure relief'], [port('inlet', 30, 60, 'south'), port('outlet', 60, 30, 'east')]),
  valve('damper', 'Damper', ['damper', 'louver', 'air', 'duct', 'HVAC']),

  vessel('tank-vertical', 'Vertical tank', ['tank', 'vertical', 'storage', 'atmospheric', 'TK'], { width: 80, height: 120 }, [port('top', 40, 0, 'north'), port('bottom', 40, 120, 'south')]),
  vessel('tank-horizontal', 'Horizontal tank', ['tank', 'horizontal', 'drum', 'bullet', 'storage'], { width: 140, height: 60 }, [port('top', 70, 0, 'north'), port('bottom', 70, 60, 'south')]),
  vessel('basin', 'Open-top tank / basin', ['basin', 'open tank', 'sump', 'pit', 'pond', 'clarifier', 'wet well'], { width: 100, height: 60 }, [port('outlet', 100, 50, 'east')]),
  vessel('pressure-vessel', 'Pressure vessel', ['vessel', 'pressure', 'reactor', 'receiver', 'column', 'V'], { width: 60, height: 120 }, vertical(120)),
  vessel('silo', 'Silo / hopper', ['silo', 'hopper', 'bin', 'bulk', 'solids'], { width: 80, height: 120 }, [port('top', 40, 0, 'north'), port('bottom', 40, 120, 'south')]),

  {
    id: 'heat-exchanger',
    category: 'process',
    name: 'Heat exchanger',
    keywords: ['heat exchanger', 'exchanger', 'HX', 'E', 'shell and tube', 'plate'],
    size: square,
    ports: [port('tube-in', 0, 30, 'west'), port('tube-out', 60, 30, 'east'), port('shell-in', 30, 0, 'north'), port('shell-out', 30, 60, 'south')],
    slots: [],
    texts: [],
  },
  { id: 'heater', category: 'process', name: 'Heater', keywords: ['heater', 'electric heater', 'heating', 'element', 'trace'], size: square, ports: inline, slots: [state('Energized'), fault], texts: [] },
  { id: 'cooler', category: 'process', name: 'Cooler', keywords: ['cooler', 'chiller', 'cooling', 'refrigeration'], size: square, ports: inline, slots: [state('Running'), fault], texts: [] },
  {
    id: 'boiler',
    category: 'process',
    name: 'Boiler',
    keywords: ['boiler', 'steam', 'hot water', 'furnace'],
    size: { width: 60, height: 80 },
    ports: [port('steam', 30, 0, 'north'), port('feed', 0, 30, 'west'), port('fuel', 30, 80, 'south')],
    slots: [state('Firing'), fault],
    texts: [],
  },
  { id: 'burner', category: 'process', name: 'Burner', keywords: ['burner', 'flame', 'firing', 'gas', 'combustion'], size: square, ports: [port('fuel', 30, 60, 'south')], slots: [state('Flame on'), fault], texts: [] },
  { id: 'filter', category: 'process', name: 'Filter / strainer', keywords: ['filter', 'strainer', 'screen', 'FLT'], size: square, ports: inline, slots: [{ ...fault, label: 'Clogged' }], texts: [] },
  {
    id: 'cyclone',
    category: 'process',
    name: 'Cyclone / separator',
    keywords: ['cyclone', 'separator', 'hydrocyclone', 'dust'],
    size: { width: 60, height: 100 },
    ports: [port('inlet', 0, 20, 'west'), port('overflow', 30, 0, 'north'), port('underflow', 30, 100, 'south')],
    slots: [],
    texts: [],
  },

  { id: 'conveyor', category: 'conveying', name: 'Belt conveyor', keywords: ['conveyor', 'belt', 'transport'], size: { width: 120, height: 40 }, ports: [], slots: [state('Running'), fault], texts: [] },
  {
    id: 'screw-feeder',
    category: 'conveying',
    name: 'Screw feeder',
    keywords: ['screw', 'feeder', 'auger', 'conveyor'],
    size: { width: 120, height: 40 },
    ports: [port('inlet', 20, 0, 'north'), port('outlet', 100, 40, 'south')],
    slots: [state('Running'), fault],
    texts: [],
  },
  { id: 'generator', category: 'conveying', name: 'Generator', keywords: ['generator', 'G', 'genset', 'alternator'], size: square, ports: [port('terminal', 30, 0, 'north')], slots: [state('Running'), fault], texts: [] },
  { id: 'transformer', category: 'conveying', name: 'Transformer', keywords: ['transformer', 'TX', 'T', 'power'], size: square, ports: vertical(60), slots: [fault], texts: [] },
  { id: 'breaker', category: 'conveying', name: 'Breaker / switch', keywords: ['breaker', 'circuit breaker', 'CB', 'switch', 'contactor', 'disconnect', 'MCC'], size: square, ports: vertical(60), slots: [state('Closed'), { ...fault, label: 'Tripped' }], texts: [] },
  { id: 'vfd', category: 'conveying', name: 'Variable-frequency drive', keywords: ['VFD', 'VSD', 'drive', 'inverter', 'frequency converter'], size: square, ports: vertical(60), slots: [state('Running'), fault], texts: [] },

  bubble('instrument-field', 'Instrument, field mounted', ['field', 'discrete', 'local']),
  bubble('instrument-panel', 'Instrument, control room', ['panel', 'control room', 'main panel']),
  bubble('instrument-local', 'Instrument, local panel', ['local panel', 'auxiliary']),
  bubble('instrument-shared', 'Instrument, shared display', ['shared display', 'DCS', 'PLC', 'HMI', 'shared control']),
  {
    id: 'value-box',
    category: 'instruments',
    name: 'Value box',
    keywords: ['value', 'number', 'readout', 'display', 'analog', 'PV', 'indicator'],
    size: { width: 100, height: 40 },
    ports: [],
    slots: [{ name: 'value', label: 'Value', kind: 'numeric', optional: false, parts: [{ part: 'value', attributes: { 'data-iron-format': '%.1f' } }] }],
    texts: ['label', 'unit'],
  },
  { id: 'level-bar', category: 'instruments', name: 'Level bar', keywords: ['level', 'bar', 'bargraph', 'gauge', 'LI'], size: { width: 20, height: 100 }, ports: [], slots: [level(false)], texts: [] },
  { id: 'status-lamp', category: 'instruments', name: 'Status lamp', keywords: ['lamp', 'light', 'status', 'indicator', 'pilot'], size: { width: 40, height: 40 }, ports: [], slots: [state('On')], texts: [] },
  {
    id: 'auto-manual',
    category: 'instruments',
    name: 'Auto/manual indicator',
    keywords: ['auto', 'manual', 'mode', 'A/M', 'hand', 'HOA'],
    size: { width: 40, height: 20 },
    ports: [],
    slots: [
      {
        name: 'mode',
        label: 'Auto',
        kind: 'bool',
        optional: false,
        parts: [
          { part: 'auto', attributes: { 'data-iron-class-true': 'state-on' } },
          { part: 'manual', attributes: { 'data-iron-class-false': 'state-on' } },
        ],
      },
    ],
    texts: [],
  },
  {
    id: 'label',
    category: 'instruments',
    name: 'Equipment label',
    keywords: ['label', 'name', 'text', 'tag number', 'caption'],
    size: { width: 80, height: 20 },
    ports: [],
    slots: [],
    texts: ['text'],
  },
  alarm(1, 'triangle'),
  alarm(2, 'diamond'),
  alarm(3, 'square'),
  alarm(4, 'circle'),
  {
    id: 'command-button',
    category: 'instruments',
    name: 'Command button',
    keywords: ['button', 'command', 'start', 'stop', 'open', 'close', 'pushbutton'],
    size: { width: 80, height: 30 },
    ports: [],
    slots: [{ name: 'command', label: 'Command', kind: 'command', optional: false, parts: [{ part: 'command', attributes: { 'data-iron-command-value': '' } }] }],
    texts: ['label'],
  },

  pipe('pipe-straight', 'Pipe, straight', ['straight', 'segment'], { width: 60, height: 20 }, [port('start', 0, 10, 'west'), port('end', 60, 10, 'east')], [
    { name: 'flow', label: 'Flowing', kind: 'bool', optional: false, parts: [{ part: 'line', attributes: { 'data-iron-animate-true': 'flow' } }] },
  ]),
  pipe('pipe-elbow', 'Pipe, elbow', ['elbow', 'bend', 'corner', '90'], { width: 40, height: 40 }, [port('start', 0, 20, 'west'), port('end', 20, 40, 'south')]),
  pipe('pipe-tee', 'Pipe, tee', ['tee', 'branch', 'junction'], { width: 40, height: 40 }, [port('start', 0, 20, 'west'), port('end', 40, 20, 'east'), port('branch', 20, 40, 'south')]),
  pipe('pipe-cross', 'Pipe, cross', ['cross', 'junction', 'four-way'], { width: 40, height: 40 }, [
    port('west', 0, 20, 'west'),
    port('east', 40, 20, 'east'),
    port('north', 20, 0, 'north'),
    port('south', 20, 40, 'south'),
  ]),
  pipe('flow-arrow', 'Flow direction arrow', ['flow', 'arrow', 'direction'], { width: 40, height: 20 }, [port('start', 0, 10, 'west'), port('end', 40, 10, 'east')]),
  pipe('reducer', 'Reducer', ['reducer', 'concentric', 'size change'], { width: 40, height: 20 }, [port('large', 0, 10, 'west'), port('small', 40, 10, 'east')]),
  pipe('end-cap', 'End cap', ['cap', 'end', 'blind', 'plug'], { width: 20, height: 20 }, [port('start', 0, 10, 'west')]),
  { ...pipe('off-page-connector', 'Off-page connector', ['off-page', 'connector', 'continuation', 'to', 'from', 'link'], { width: 100, height: 20 }, [port('start', 0, 10, 'west')]), texts: ['label'] },
];

export const SYMBOLS: readonly SymbolSpec[] = DEFINED.map((s) => (SHORT_NAMES[s.id] ? { ...s, short: SHORT_NAMES[s.id] } : s));

export function symbolById(id: string): SymbolSpec | undefined {
  return SYMBOLS.find((s) => s.id === id);
}

export function searchSymbols(query: string): SymbolSpec[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const haystack = (s: SymbolSpec) => [s.id, s.name, CATEGORIES[s.category], ...s.keywords].join(' ').toLowerCase();
  return SYMBOLS.filter((s) => words.every((w) => haystack(s).includes(w)));
}
