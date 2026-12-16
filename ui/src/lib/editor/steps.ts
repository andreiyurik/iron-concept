const PAST: [RegExp, string][] = [
  [/^binding of (.+) to (.+)$/, 'bound $1 to $2'],
  [/^setting of (.+)$/, 'set $1'],
  [/^removal of the id of (.+)$/, 'removed the id of $1'],
  [/^removal of (.+)$/, 'removed $1'],
  [/^addition of (.+)$/, 'added $1'],
  [/^creation of (.+)$/, 'created $1'],
  [/^insertion of (.+)$/, 'inserted $1'],
  [/^move of (.+)$/, 'moved $1'],
  [/^deletion of (.+)$/, 'deleted $1'],
  [/^duplicate of (.+)$/, 'duplicated $1'],
  [/^paste of (.+)$/, 'pasted $1'],
  [/^ungroup of (.+)$/, 'ungrouped $1'],
  [/^group of (.+)$/, 'grouped $1'],
  [/^bring to front of (.+)$/, 'brought $1 to the front'],
  [/^send to back of (.+)$/, 'sent $1 to the back'],
  [/^bring forward of (.+)$/, 'brought $1 forward'],
  [/^send backward of (.+)$/, 'sent $1 backward'],
  [/^alignment (\S+) to the (\S+) of (.+)$/, 'aligned $3 $1 to the $2'],
  [/^distribution (across|down) of (.+)$/, 'distributed $2 $1'],
  [/^naming of (.+) (#\S+)$/, 'named $1 $2'],
  [/^resize of (.+)$/, 'resized $1'],
];

export function pastTense(label: string): string {
  for (const [pattern, done] of PAST) if (pattern.test(label)) return label.replace(pattern, done);
  return `changed the ${label}`;
}
