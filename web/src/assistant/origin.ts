// Where a chat was started: a normal chat, or one asked from a note, a board or a folder. The
// server keeps it as `note:<path>`, `board:<path>` or `folder:<path>` (older chats and @mnemo
// requests carry it in their scope instead).

export type OriginKind = 'note' | 'board' | 'folder';

export interface Origin {
  kind: OriginKind;
  /** The vault path of the note, board or folder. */
  path: string;
  /** What to call it: the note's file name without .md, or the folder's last part. */
  name: string;
}

/** A chat's origin from what the server sends (`origin`, else its `scope`); null for a normal
 *  chat. `isBoard` tells a board from a note when only the scope says "note". */
export function originOf(origin: string | null | undefined, scope: string, isBoard: (path: string) => boolean = () => false): Origin | null {
  const raw = origin || (scope.startsWith('note:') || scope.startsWith('folder:') ? scope : '');
  const cut = raw.indexOf(':');
  if (cut < 0) return null;
  const kind = raw.slice(0, cut);
  const path = raw.slice(cut + 1);
  if (!path || (kind !== 'note' && kind !== 'board' && kind !== 'folder')) return null;
  const last = path.split('/').filter(Boolean).pop() || path;
  const name = kind === 'folder' ? last : last.replace(/\.md$/i, '');
  return { kind: kind === 'note' && isBoard(path) ? 'board' : kind, path, name };
}

/** The icon of an origin (outline icons of the app's set). */
export function originIcon(o: Origin | null): string {
  return !o ? 'chat' : o.kind === 'board' ? 'kanban' : o.kind;
}
