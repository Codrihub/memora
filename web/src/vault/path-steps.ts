// The steps of a folder's path, and which of them a phone's one-line path leaves out.

/** Every folder on the way to `folder`, the outermost first. */
export const stepsTo = (folder: string): string[] => (folder ? folder.split('/').map((_, i, a) => a.slice(0, i + 1).join('/')) : []);

/** Two folders fit in the row; of more, only the nearest one stays. */
export function foldSteps(folders: string[]): { folded: string[]; kept: string[] } {
  const at = folders.length > 2 ? folders.length - 1 : 0;
  return { folded: folders.slice(0, at), kept: folders.slice(at) };
}
