// Pure layout: no DOM, so it can be tested on its own.

/**
 * Stacks notes beside their passages. The active one sits exactly where it wants to;
 * the others move just enough to make room.
 * @param {{id: any, y: number, h: number}[]} items
 * @returns {Map<any, number>} top of each note
 */
export function placeNotes(items, activeId, gap) {
  const notes = items.map((n) => ({ ...n })).sort((a, b) => a.y - b.y);
  const active = notes.findIndex((n) => n.id === activeId);
  const pivot = Math.max(active, 0);
  for (let i = pivot + 1; i < notes.length; i++) {
    notes[i].y = Math.max(notes[i].y, notes[i - 1].y + notes[i - 1].h + gap);
  }
  for (let i = pivot - 1; i >= 0; i--) {
    notes[i].y = Math.min(notes[i].y, notes[i + 1].y - notes[i].h - gap);
  }
  return new Map(notes.map((n) => [n.id, n.y]));
}

/** "9:14" today, "Tue 9:14" this week, otherwise a date. */
export function when(iso, now = new Date(), locale) {
  const date = new Date(iso);
  if (isNaN(date)) return '';
  const time = date.toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' });
  if (date.toDateString() === now.toDateString()) return time;
  if (now - date < 6 * 864e5 && now > date) return `${date.toLocaleDateString(locale, { weekday: 'short' })} ${time}`;
  return date.toLocaleDateString(locale, { day: 'numeric', month: 'short', ...(date.getFullYear() !== now.getFullYear() && { year: 'numeric' }) });
}

/** Splits a comment into the user's words and any replies ("Claude: ..."). */
export function splitReplies(body) {
  const parts = [{ who: null, text: [] }];
  for (const line of body.split('\n')) {
    const reply = /^(Claude|Me):\s*(.*)$/.exec(line);
    if (reply) parts.push({ who: reply[1], text: [reply[2]] });
    else parts.at(-1).text.push(line);
  }
  return parts.map((p) => ({ who: p.who, text: p.text.join('\n').trim() })).filter((p) => p.text);
}
