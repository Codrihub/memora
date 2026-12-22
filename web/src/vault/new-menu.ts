// "New": one button that offers a note or a board, in the folder it belongs to. A small menu by the
// button on wider screens, a bottom sheet on phones. N and B do the same from the keyboard.

import { t } from '../i18n';
import { I } from './icons';
import { nav } from './nav';
import { openMenu } from './ui';

/** Offer a new note or a new board in `folder` ('' = the top level). */
export function openNewMenu(anchor: HTMLElement, folder: string): void {
  openMenu(
    [
      { label: t('Note'), desc: t('A page of text, with links and tags'), icon: I.newNote, hint: 'N', run: () => nav.newNote(folder) },
      { label: t('Board'), desc: t('Lanes of cards to drag, tick off and share with agents'), icon: I.board, hint: 'B', run: () => nav.newBoard(folder) },
    ],
    anchor,
    t('New'),
  );
}
