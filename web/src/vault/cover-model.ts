// A note's cover, kept in its frontmatter as one line so any editor or agent can set it:
//   cover: sea                      a drawn scene (its id)
//   cover: "#f0b48c"                a plain colour
//   cover: harbour.png              a picture beside the note, one elsewhere in the vault
//                                   (Trips/harbour.png) or an https address
// Pure, so it runs in tests too.

export type Cover = { kind: 'scene'; id: string } | { kind: 'color'; hex: string } | { kind: 'image'; src: string };

const decoded = (s: string): string => {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
};

/** The cover `value` stands for on a note of `folder`; null when there is none or it cannot be shown. */
export function parseCover(value: string, scenes: readonly string[], folder: string): Cover | null {
  const v = value.trim();
  if (scenes.includes(v.toLowerCase())) return { kind: 'scene', id: v.toLowerCase() };
  if (/^#[0-9a-f]{6}$/i.test(v)) return { kind: 'color', hex: v.toLowerCase() };
  if (/^https:\/\/\S+$/i.test(v)) return { kind: 'image', src: v };
  const file = decoded(v.replace(/^path:|^\.\//, ''));
  if (!/\.(png|jpe?g|webp|gif)$/i.test(file) || /^[a-z][a-z0-9+.-]*:|^\/|(^|\/)\.\.(\/|$)/i.test(file)) return null;
  const path = file.includes('/') || !folder ? file : `${folder}/${file}`;
  return { kind: 'image', src: `/api/vault/file?path=${encodeURIComponent(path)}` };
}

const isFence = (line: string): boolean => line.trimEnd() === '---';

/** `cover` as the frontmatter of `text` has it ('' when it is not there). */
export function coverIn(text: string): string {
  const lines = text.split('\n');
  const end = isFence(lines[0]) ? lines.findIndex((l, i) => i > 0 && isFence(l)) : -1;
  const line = lines.slice(1, Math.max(1, end)).find((l) => /^cover\s*:/.test(l));
  return line ? line.slice(line.indexOf(':') + 1).trim().replace(/^(["'])(.*)\1$/, '$2') : '';
}

/** `text` with its cover set to `value`, or without one when it is ''. Nothing else changes. */
export function withCover(text: string, value: string): string {
  const eol = /\r\n/.test(text) ? '\r\n' : '\n';
  // A colour starts with `#`, which YAML reads as a comment unless it is quoted.
  const line = value && `cover: ${/^[\w./ -]+$/.test(value) ? value : JSON.stringify(value)}`;
  const lines = text.split(/\r?\n/);
  const end = isFence(lines[0]) ? lines.findIndex((l, i) => i > 0 && isFence(l)) : -1;
  if (end < 0) return line ? ['---', line, '---', text].join(eol) : text;
  const at = lines.findIndex((l, i) => i > 0 && i < end && /^cover\s*:/.test(l));
  if (at < 0 && !line) return text;
  if (at < 0) lines.splice(end, 0, line);
  else if (line) lines[at] = line;
  else lines.splice(at, 1);
  // Frontmatter that held nothing but the cover goes with it.
  if (!line && end === 2) lines.splice(0, 2);
  return lines.join(eol);
}
