// Tests for the Canvas editor's Markdown model: blocks, inline trees and their writers.
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { highlightAt, linkAt, rangeHas, setHighlight, setLink, toggleMark } from '../src/vault/md-inline';
import { hlSpec, numberHighlights } from '../src/ui/highlight';
import {
  escapeLineStart,
  indentItem,
  indentUnit,
  insertMarkdown,
  type ItemData,
  moveBlock,
  nextItem,
  parseBlocks,
  parseDoc,
  readBlock,
  removeBlock,
  replaceBlock,
  sameData,
  serializeDoc,
  shortcutFor,
  shortcutSrc,
  slashSrc,
  tableAdd,
  type TableData,
  tableCells,
  toggleTask,
  turnInto,
  writeBlock,
  type BlockData,
} from '../src/vault/blocks.ts';
import {
  type Inline,
  inlineLength,
  mentionAtom,
  parseInline,
  sameInline,
  serializeInline,
  splitInline,
  tagAtom,
  wikiAtom,
} from '../src/vault/md-inline.ts';

const RICH = `---
title: Launch plan
tags: [work, plans]
created: 2026-11-02
---

# Launch plan

Intro with **bold**, *italic*, ~~strike~~, \`code\`, a [link](https://example.com/a?b=1 "Title") and <https://example.com>.
Links to [[Roadmap]], [[Projects/Atlas|the atlas]], [[Roadmap#Q3 goals]] and [[Specs#API|API spec]].
Tags: #work #plans/2026 and a heading-ish #tag. Ask @mnemo: what is due? Ping @claude-code about it.

## Lists

- first
- second with [[Note]]
  - nested two spaces
    - nested four
\t- tab nested
* star item
+ plus item
1. one
2. two
10) ten
- [ ] open task
- [x] done task
  - [X] nested done

> A quote with **bold**
> second line
>
> - a list in a quote
> > nested quote

> [!note] A callout
> Body of the callout

\`\`\`ts
const a = 1; // **not bold**
  indented()
\`\`\`

~~~
tilde fence with \`\`\` inside
~~~

| Name | Link | Note |
| :--- | :---: | ---: |
| A | [[Projects/Atlas\\|Atlas]] | \`a|b\` |
| B \\| C | x | |

---
***
___

![Diagram](path:diagram.png)
![[photo.jpg|300]]
![Spaced](<images/my pic.png> "Caption title")

![[Sprint board]]

Text with footnote[^1] and an HTML <span style="color:red">span</span>.

[^1]: The footnote text.

<details>
<summary>More</summary>
Hidden *text*
</details>

<!-- a comment -->

$$
e = mc^2
$$

Emoji 🎉 and RTL: שלום עולם, مرحبا بالعالم.
Line with trailing spaces   
\tTab-indented line
    Four-space indented line
${'Very long line '.repeat(400)}end.
Literal \\*stars\\* and \\_under\\_ and \\[brackets\\] and \\# hash and \\\`tick\\\`.
`;

test('every note reads back byte for byte with no edits', () => {
  const corpus = [
    RICH,
    RICH.replace(/\n/g, '\r\n'),
    RICH.trimEnd(),
    '\n\n  \nleading blank lines\n\n\n',
    '\uFEFF# With a byte order mark\n',
    '',
    '\n',
    '   ',
    'no newline at end',
    '---\nnot: closed\n',
    '---\nweird: [a, b]\n  - nested yaml\n---\nbody\n',
    '```\nunclosed fence\n\nstill code',
    '- a\n- b\n\n\n- c\n   \n',
    'mixed\r\nline\nbreaks\r\n',
    'lone\rcarriage return\n',
    '> quote at end',
    '| a | b |\n|---|---|\n| 1 | 2 |',
    'a | b\n--|--\n',
  ];
  for (const md of corpus) assert.equal(serializeDoc(parseDoc(md)), md, JSON.stringify(md.slice(0, 60)));
});

test('blocks get the kinds of the renderer', () => {
  const kinds = parseDoc(RICH).blocks.map((b) => b.kind);
  assert.equal(kinds[0], 'frontmatter');
  assert.equal(kinds[1], 'heading');
  for (const k of ['paragraph', 'item', 'quote', 'code', 'table', 'rule', 'image', 'embed', 'raw'] as const) assert.ok(kinds.includes(k), k);
  const d = parseDoc(RICH);
  const embed = d.blocks.find((b) => b.kind === 'embed')!;
  assert.equal(embed.src, '![[Sprint board]]');
  assert.equal(d.blocks.filter((b) => b.kind === 'image').length, 3);
  assert.equal(d.blocks.filter((b) => b.kind === 'quote').length, 2);
  assert.equal(d.blocks.filter((b) => b.kind === 'rule').length, 3);
  const code = d.blocks.filter((b) => b.kind === 'code');
  assert.equal(code.length, 2);
  assert.ok(code[1].src.includes('tilde fence'));
});

test('reading and writing an untouched block gives its own text back', () => {
  for (const md of [RICH, RICH.replace(/\n/g, '\r\n')]) {
    const d = parseDoc(md);
    for (const b of d.blocks) {
      const data = readBlock(b);
      if (data.kind === 'raw' || data.kind === 'rule') continue;
      // The editor keeps a block's source when its content did not change.
      assert.ok(sameData(data, readBlock({ kind: b.kind, src: writeBlock(data, d.eol) })), b.src);
    }
  }
});

/** Edit block `i` of `md` with `fn` and check that the other blocks kept their bytes. */
function edit(md: string, find: (src: string) => boolean, fn: (d: BlockData) => BlockData): { out: string; src: string } {
  const doc = parseDoc(md);
  const i = doc.blocks.findIndex((b) => find(b.src));
  assert.ok(i >= 0, 'block not found');
  const before = doc.blocks.map((b) => b.src);
  const src = writeBlock(fn(readBlock(doc.blocks[i])), doc.eol);
  replaceBlock(doc, i, src);
  const out = serializeDoc(doc);
  // Every other block is still in the text, unchanged.
  before.forEach((s, k) => {
    if (k !== i) assert.ok(out.includes(s), `neighbour changed: ${s.slice(0, 40)}`);
  });
  return { out, src };
}

const para = (d: BlockData): Inline[] => (d as { inl: Inline[] }).inl;
const withInl = (d: BlockData, inl: Inline[]): BlockData => ({ ...(d as object), inl }) as BlockData;

test('formatting one paragraph rewrites only that paragraph', () => {
  const md = 'First line.\n\nPlain words here.\n\nLast **line**.\n';
  const cases: [Inline[], string][] = [
    [[{ t: 'text', v: 'Plain ' }, { t: 'strong', c: [{ t: 'text', v: 'words' }] }, { t: 'text', v: ' here.' }], 'Plain **words** here.'],
    [[{ t: 'text', v: 'Plain ' }, { t: 'em', c: [{ t: 'text', v: 'words' }] }, { t: 'text', v: ' here.' }], 'Plain *words* here.'],
    [[{ t: 'text', v: 'Plain ' }, { t: 'del', c: [{ t: 'text', v: 'words' }] }, { t: 'text', v: ' here.' }], 'Plain ~~words~~ here.'],
    [[{ t: 'text', v: 'Plain ' }, { t: 'code', v: 'words' }, { t: 'text', v: ' here.' }], 'Plain `words` here.'],
    [[{ t: 'text', v: 'Plain ' }, { t: 'link', href: 'https://ex.com/x', tail: '', c: [{ t: 'text', v: 'words' }] }, { t: 'text', v: ' here.' }], 'Plain [words](https://ex.com/x) here.'],
    [[{ t: 'text', v: 'Plain ' }, wikiAtom('Projects/Atlas', 'the atlas', 'Goals'), { t: 'text', v: ' here.' }], 'Plain [[Projects/Atlas#Goals|the atlas]] here.'],
    [[{ t: 'text', v: 'Plain ' }, tagAtom('work/q3'), { t: 'text', v: ' here.' }], 'Plain #work/q3 here.'],
    [[{ t: 'text', v: 'Plain ' }, mentionAtom('mnemo'), { t: 'text', v: ' summarise' }], 'Plain @mnemo: summarise'],
    [[{ t: 'text', v: 'Plain ' }, { t: 'img', alt: 'cat', src: 'path:cat.png', title: null, raw: '![cat](path:cat.png)' }, { t: 'text', v: ' here.' }], 'Plain ![cat](path:cat.png) here.'],
    [[{ t: 'text', v: 'Plain ' }, { t: 'embed', target: 'Sprint', opt: null, raw: '![[Sprint]]' }], 'Plain ![[Sprint]]'],
  ];
  for (const [inl, want] of cases) {
    const { out, src } = edit(md, (s) => s.startsWith('Plain'), (d) => withInl(d, inl));
    assert.equal(src, want);
    assert.equal(out, `First line.\n\n${want}\n\nLast **line**.\n`);
    assert.ok(sameInline(parseInline(src), inl), want);
  }
});

test('nested formatting has one spelling that reads back the same', () => {
  const t = (v: string): Inline => ({ t: 'text', v });
  const cases: [Inline[], string][] = [
    [[{ t: 'strong', c: [t('a '), { t: 'em', c: [t('b')] }, t(' c')] }], '**a** ***b*** **c**'],
    [[{ t: 'em', c: [t('a '), { t: 'strong', c: [t('b')] }, t(' c')] }], '*a **b** c*'],
    [[{ t: 'strong', c: [t(' spaced ')] }], ' **spaced** '],
    [[{ t: 'link', href: 'https://x.io', tail: '', c: [{ t: 'strong', c: [t('bold link')] }] }], '[**bold link**](https://x.io)'],
    [[{ t: 'del', c: [{ t: 'em', c: [t('both')] }] }], '~~*both*~~'],
  ];
  for (const [inl, want] of cases) {
    const md = serializeInline(inl);
    assert.equal(md, want);
    assert.ok(sameInline(parseInline(md), inl), want);
  }
});

test('literal syntax characters are escaped only where they would be read as syntax', () => {
  const t = (v: string): Inline[] => [{ t: 'text', v }];
  assert.equal(serializeInline(t('2 * 3 = 6')), '2 * 3 = 6');
  assert.equal(serializeInline(t('snake_case_name')), 'snake_case_name');
  assert.equal(serializeInline(t('price #1 and C# code')), 'price #1 and C# code');
  assert.equal(serializeInline(t('**not bold**')), '\\*\\*not bold\\*\\*');
  assert.equal(serializeInline(t('*not italic*')), '\\*not italic\\*');
  assert.equal(serializeInline(t('_not italic_')), '\\_not italic\\_');
  assert.equal(serializeInline(t('[[not a link]]')), '\\[\\[not a link\\]\\]');
  assert.equal(serializeInline(t('`not code`')), '\\`not code\\`');
  assert.equal(serializeInline(t('~~not struck~~')), '\\~\\~not struck\\~\\~');
  assert.equal(serializeInline(t('a \\ backslash')), 'a \\ backslash');
  assert.equal(serializeInline(t('keep \\*this\\*')), 'keep \\\\\\*this\\\\\\*');
  for (const v of ['**not bold**', '*x*', '_x_', '[[x]]', '`x`', '~~x~~', 'a\\*b', 'x [y](https://z.io) w', '![a](b)']) {
    assert.ok(sameInline(parseInline(serializeInline(t(v))), t(v)), v);
  }
  // A "!" before a link would turn it into an image.
  const bang: Inline[] = [{ t: 'text', v: 'Wow!' }, wikiAtom('Note')];
  const md = serializeInline(bang);
  assert.equal(md, 'Wow\\![[Note]]');
  assert.ok(sameInline(parseInline(md), bang));
  // A paragraph that starts like another block is escaped at the start.
  assert.equal(escapeLineStart('# not a heading'), '\\# not a heading');
  assert.equal(escapeLineStart('- not a list'), '\\- not a list');
  assert.equal(escapeLineStart('3. not numbered'), '3\\. not numbered');
  assert.equal(escapeLineStart('> not a quote'), '\\> not a quote');
  assert.equal(escapeLineStart('---'), '\\---');
  assert.equal(escapeLineStart('#tag stays'), '#tag stays');
  for (const v of ['# not a heading', '- not a list', '3. not numbered', '> not a quote', '---', '```']) {
    const d = parseDoc(escapeLineStart(v));
    assert.equal(d.blocks[0].kind, 'paragraph', v);
    const r = readBlock(d.blocks[0]);
    assert.equal(r.kind === 'paragraph' ? r.inl.map((n) => (n.t === 'text' ? n.v : '')).join('') : '', v);
  }
});

test('the inline parser reads Memora notes like the reader does', () => {
  const n = parseInline('a **b** *c* ~~d~~ `e` [f](https://g.io) [[H|i]] ![[j.png]] ![k](l.png) #m @mnemo: x');
  const kinds = n.map((x) => x.t);
  for (const k of ['strong', 'em', 'del', 'code', 'link', 'wiki', 'embed', 'img', 'tag', 'mention']) assert.ok(kinds.includes(k as Inline['t']), k);
  // Not tags: inside words, numbers only, after a colon; not mentions: e-mail addresses.
  assert.ok(!parseInline('a#b #2026 http://x/#frag').some((x) => x.t === 'tag'));
  assert.ok(!parseInline('me@example.com').some((x) => x.t === 'mention'));
  // Not a link: only http(s) targets are links.
  assert.ok(!parseInline('[a](note.md)').some((x) => x.t === 'link'));
  // Intraword asterisks are literal.
  assert.deepEqual(parseInline('2*3*4'), [{ t: 'text', v: '2*3*4' }]);
  const w = parseInline('[[Roadmap#Q3|plan]]')[0];
  assert.deepEqual(w, { t: 'wiki', target: 'Roadmap#Q3', alias: 'plan', raw: '[[Roadmap#Q3|plan]]' });
});

test('editing headings, items, tasks, quotes, code and tables keeps the neighbours', () => {
  const md = RICH;
  // Heading level change.
  let r = edit(md, (s) => s === '## Lists', (d) => ({ ...(d as object), level: 3 }) as BlockData);
  assert.equal(r.src, '### Lists');
  // Task toggled (only that character changes).
  assert.equal(toggleTask('- [ ] open task'), '- [x] open task');
  assert.equal(toggleTask('  - [X] nested done'), '  - [ ] nested done');
  assert.equal(toggleTask('1. [ ] numbered task'), '1. [x] numbered task');
  r = edit(md, (s) => s === '- [x] done task', (d) => ({ ...(d as ItemData), task: ' ' }));
  assert.equal(r.src, '- [ ] done task');
  // Indent and outdent.
  const doc = parseDoc(md);
  assert.equal(indentUnit(doc), '\t');
  assert.equal(indentUnit(parseDoc('- a\n   - b\n')), '   ');
  assert.equal(indentUnit(parseDoc('- a\n')), '  ');
  r = edit(md, (s) => s === '- first', (d) => indentItem(d as ItemData, '  ', 1));
  assert.equal(r.src, '  - first');
  r = edit(md, (s) => s === '    - nested four', (d) => indentItem(d as ItemData, '  ', -1));
  assert.equal(r.src, '  - nested four');
  r = edit(md, (s) => s === '\t- tab nested', (d) => indentItem(d as ItemData, '  ', -1));
  assert.equal(r.src, '- tab nested');
  // The next item of a numbered list counts up; a ticked task comes unticked.
  const ol = readBlock({ kind: 'item', src: '2. two' }) as ItemData;
  assert.equal(writeBlock(nextItem(ol, [{ t: 'text', v: 'three' }])), '3. three');
  const tk = readBlock({ kind: 'item', src: '- [x] done' }) as ItemData;
  assert.equal(writeBlock(nextItem(tk)), '- [ ] ');
  // Quote: one changed line is rewritten, the others keep their bytes.
  r = edit(md, (s) => s.startsWith('> A quote'), (d) => {
    const q = d as Extract<BlockData, { kind: 'quote' }>;
    return { ...q, lines: q.lines.map((l, i) => (i === 1 ? { raw: l.raw, inl: [{ t: 'text', v: 'changed line' }] } : l)) };
  });
  assert.equal(r.src, '> A quote with **bold**\n> changed line\n>\n> - a list in a quote\n> > nested quote');
  // Code fence content.
  r = edit(md, (s) => s.startsWith('```ts'), (d) => ({ ...(d as object), body: 'let b = 2;\n```inner' }) as BlockData);
  assert.equal(r.src, '~~~ts\nlet b = 2;\n```inner\n~~~');
  r = edit(md, (s) => s.startsWith('```ts'), (d) => ({ ...(d as object), body: 'let b = 2;' }) as BlockData);
  assert.equal(r.src, '```ts\nlet b = 2;\n```');
  // Table cell: only that row is rewritten; a pipe in the cell is escaped.
  r = edit(md, (s) => s.startsWith('| Name'), (d) => {
    const tb = d as TableData;
    return { ...tb, rows: tb.rows.map((row, i) => (i === 2 ? ['B | D', 'y', ''] : row)) };
  });
  assert.equal(
    r.src,
    '| Name | Link | Note |\n| :--- | :---: | ---: |\n| A | [[Projects/Atlas\\|Atlas]] | `a|b` |\n| B \\| D | y |  |',
  );
  assert.deepEqual(tableCells('| A | [[Projects/Atlas\\|Atlas]] | `a|b` |'), ['A', '[[Projects/Atlas|Atlas]]', '`a|b`']);
  const t2 = tableAdd(readBlock({ kind: 'table', src: '| a | b |\n| --- | --- |\n| 1 | 2 |' }) as TableData, 'col');
  assert.equal(writeBlock(t2), '| a | b |  |\n| --- | --- | --- |\n| 1 | 2 |  |');
  const t3 = tableAdd(readBlock({ kind: 'table', src: '| a | b |\n| --- | --- |\n| 1 | 2 |' }) as TableData, 'row');
  assert.equal(writeBlock(t3), '| a | b |\n| --- | --- |\n| 1 | 2 |\n|  |  |');
  // CRLF notes stay CRLF.
  const crlf = RICH.replace(/\n/g, '\r\n');
  r = edit(crlf, (s) => s.startsWith('> A quote'), (d) => {
    const q = d as Extract<BlockData, { kind: 'quote' }>;
    return { ...q, lines: [...q.lines, { raw: null, inl: [{ t: 'text', v: 'added' }] }] };
  });
  assert.ok(r.src.endsWith('> > nested quote\r\n> added'));
  assert.ok(!/[^\r]\n/.test(r.out), 'a bare LF crept into a CRLF note');
});

test('images, embeds and frontmatter', () => {
  let r = edit(RICH, (s) => s.startsWith('![Diagram]'), (d) => {
    const m = d as Extract<BlockData, { kind: 'image' }>;
    return { ...m, node: { ...m.node, raw: m.node.raw.replace('![Diagram]', '![Flow chart]') } };
  });
  assert.equal(r.src, '![Flow chart](path:diagram.png)');
  const fm = readBlock(parseDoc(RICH).blocks[0]);
  assert.equal(fm.kind, 'frontmatter');
  if (fm.kind !== 'frontmatter' || !fm.rows) throw new Error('rows');
  assert.deepEqual(
    fm.rows.map((x) => [x.key, x.value]),
    [
      ['title', 'Launch plan'],
      ['tags', '[work, plans]'],
      ['created', '2026-11-02'],
    ],
  );
  r = edit(RICH, (s) => s.startsWith('---\ntitle'), (d) => {
    const f = d as Extract<BlockData, { kind: 'frontmatter' }>;
    return { ...f, rows: [...f.rows!.map((x) => (x.key === 'tags' ? { key: 'tags', value: '[work, plans, q3]', raw: null } : x)), { key: 'status', value: 'draft', raw: null }] };
  });
  assert.equal(r.src, '---\ntitle: Launch plan\ntags: [work, plans, q3]\ncreated: 2026-11-02\nstatus: draft\n---');
  // Frontmatter that is not simple rows is edited as written.
  const odd = readBlock(parseDoc('---\na: 1\n  - x\n---\n').blocks[0]);
  assert.equal(odd.kind === 'frontmatter' && odd.rows, null);
});

test('inserting, removing and moving blocks', () => {
  const doc = parseDoc('# T\n\nOne\n\nTwo\n');
  insertMarkdown(doc, 1, 'New');
  assert.equal(serializeDoc(doc), '# T\n\nOne\n\nNew\n\nTwo\n');
  insertMarkdown(doc, doc.blocks.length - 1, '- a\n- b');
  assert.equal(serializeDoc(doc), '# T\n\nOne\n\nNew\n\nTwo\n\n- a\n- b\n');
  removeBlock(doc, 2);
  assert.equal(serializeDoc(doc), '# T\n\nOne\n\nTwo\n\n- a\n- b\n');
  moveBlock(doc, 2, 1);
  assert.equal(serializeDoc(doc), '# T\n\nTwo\n\nOne\n\n- a\n- b\n');
  // A list stays tight; a note without a final line break keeps none.
  const l = parseDoc('- a\n- b');
  insertMarkdown(l, 0, '- c');
  assert.equal(serializeDoc(l), '- a\n- c\n- b');
  insertMarkdown(l, 2, 'after');
  assert.equal(serializeDoc(l), '- a\n- c\n- b\n\nafter');
  // Empty paragraphs (a caret place) write nothing.
  const e = parseDoc('A\n\nB\n');
  insertMarkdown(e, 0, '');
  e.blocks.splice(1, 0, { id: -1, kind: 'paragraph', src: '', eol: '\n', gap: '\n', fresh: true });
  assert.equal(serializeDoc(e), 'A\n\nB\n');
  // Replacing a block with text that reads as two blocks splits it.
  const s = parseDoc('A\n\nB\n');
  replaceBlock(s, 0, 'A1\nA2');
  assert.equal(s.blocks.length, 3);
  assert.equal(serializeDoc(s), 'A1\nA2\n\nB\n');
  assert.equal(parseBlocks('x\n\n- y').length, 2);
});

test('shortcuts and the "/" menu write the right Markdown', () => {
  const cases: [string, string, string][] = [
    ['# ', 'Title', '# Title'],
    ['## ', 'Title', '## Title'],
    ['### ', 'Title', '### Title'],
    ['- ', 'item', '- item'],
    ['* ', 'item', '* item'],
    ['1. ', 'first', '1. first'],
    ['3) ', 'third', '3) third'],
    ['[] ', 'todo', '- [ ] todo'],
    ['[ ] ', 'todo', '- [ ] todo'],
    ['- [ ] ', 'todo', '- [ ] todo'],
    ['> ', 'quoted', '> quoted'],
    ['```', '', '```\n```'],
    ['---', '', '---'],
  ];
  for (const [prefix, rest, want] of cases) {
    const sc = shortcutFor(prefix);
    assert.ok(sc, prefix);
    assert.equal(shortcutSrc(sc!, rest), want, prefix);
  }
  assert.equal(shortcutFor('#tag'), null);
  assert.equal(shortcutFor('#### '), null);
  assert.equal(shortcutFor('-'), null);
  assert.equal(slashSrc('h2'), '## ');
  assert.equal(slashSrc('ol'), '1. ');
  assert.equal(slashSrc('task'), '- [ ] ');
  assert.equal(slashSrc('code'), '```\n```');
  assert.equal(slashSrc('table'), '| Column 1 | Column 2 |\n| --- | --- |\n|  |  |');
  assert.equal(slashSrc('rule'), '---');
  assert.equal(slashSrc('mention'), '@mnemo: ');
  for (const k of ['h1', 'ul', 'quote', 'code', 'table', 'rule'] as const) {
    const kind = parseDoc(slashSrc(k) + 'x'.repeat(k === 'code' || k === 'table' || k === 'rule' ? 0 : 1)).blocks[0].kind;
    assert.equal(kind, { h1: 'heading', ul: 'item', quote: 'quote', code: 'code', table: 'table', rule: 'rule' }[k], k);
  }
  const lines: Inline[][] = [[{ t: 'strong', c: [{ t: 'text', v: 'a' }] }], [{ t: 'text', v: 'b' }]];
  assert.equal(turnInto(lines, 'quote'), '> **a**\n> b');
  assert.equal(turnInto(lines, 'ol'), '1. **a**\n2. b');
  assert.equal(turnInto(lines, 'h2'), '## **a** b');
  assert.equal(turnInto([[{ t: 'text', v: '# x' }]], 'paragraph'), '\\# x');
});

test('splitting a line at the caret', () => {
  const n = parseInline('ab **cd** [[E]] f');
  assert.equal(inlineLength(n), 9);
  const [a, b] = splitInline(n, 4);
  assert.equal(serializeInline(a), 'ab **c**');
  assert.equal(serializeInline(b), '**d** [[E]] f');
  const [c, d] = splitInline(n, 7);
  assert.equal(serializeInline(c), 'ab **cd** [[E]]');
  assert.equal(serializeInline(d), ' f');
});

test('formatting a range keeps offsets, tags and mentions', () => {
  const n = parseInline('hi #tag and @mnemo: go far');
  const len = inlineLength(n);
  const b = toggleMark(n, 11, 13, 'strong');
  assert.equal(serializeInline(b), 'hi #tag and @mnemo: **go** far');
  assert.equal(inlineLength(b), len);
  assert.ok(b.some((x) => x.t === 'tag') && b.some((x) => x.t === 'mention'));
  assert.ok(rangeHas(b, 11, 13, 'strong'));
  assert.equal(serializeInline(toggleMark(b, 11, 13, 'strong')), 'hi #tag and @mnemo: go far');
  const w = parseInline('one two three');
  assert.equal(serializeInline(toggleMark(w, 4, 7, 'em')), 'one *two* three');
  assert.equal(serializeInline(toggleMark(w, 4, 7, 'del')), 'one ~~two~~ three');
  assert.equal(serializeInline(toggleMark(w, 4, 7, 'code')), 'one `two` three');
  assert.equal(serializeInline(toggleMark(parseInline('one `two` three'), 4, 7, 'code')), 'one two three');
  // Bold over part of a bold run takes it away there only.
  assert.equal(serializeInline(toggleMark(parseInline('**abcd**'), 1, 3, 'strong')), '**a**bc**d**');
  // Code over a link to a note does nothing (it would change the text).
  const wl = parseInline('a [[B]] c');
  assert.deepEqual(toggleMark(wl, 0, 3, 'code'), wl);
});

test('links over a range', () => {
  const n = parseInline('see the docs now');
  const l = setLink(n, 8, 12, 'https://example.org/x');
  assert.equal(serializeInline(l), 'see the [docs](https://example.org/x) now');
  assert.deepEqual(linkAt(l, 10), { href: 'https://example.org/x', s: 8, e: 12 });
  assert.equal(linkAt(l, 2), null);
  assert.equal(serializeInline(setLink(l, 8, 12, null)), 'see the docs now');
  const bold = parseInline('a **bold** b');
  assert.equal(serializeInline(setLink(bold, 2, 6, 'https://x.io')), 'a [**bold**](https://x.io) b');
});

test('a shortcut typed into a paragraph turns it into that block', () => {
  for (const [typed, kind] of [
    ['## ', 'heading'],
    ['- ', 'item'],
    ['- [ ] ', 'item'],
    ['> ', 'quote'],
    ['1. ', 'item'],
  ] as const) {
    const doc = parseDoc('Intro\n\nx\n');
    const b = doc.blocks[1];
    // The editor writes the new text into the block first, then asks for it again.
    b.src = typed;
    const out = replaceBlock(doc, 1, typed);
    assert.equal(out.length, 1, typed);
    assert.equal(out[0].kind, kind, typed);
    assert.equal(doc.blocks[1].kind, kind, typed);
    assert.equal(serializeDoc(doc), 'Intro\n\n' + typed + '\n', typed);
  }
  // Same text, same kind: the block itself is kept.
  const doc = parseDoc('Intro\n\nplain\n');
  const b = doc.blocks[1];
  assert.equal(replaceBlock(doc, 1, 'plain')[0], b);
});

test('web addresses on their own are links, and stay as typed', () => {
  const href = (s: string): string[] => parseInline(s).flatMap((n) => (n.t === 'link' ? [n.href] : []));
  for (const [text, url] of [
    ['see https://e.com/a_b?x=1&y=2.', 'https://e.com/a_b?x=1&y=2'],
    ['(http://e.com/a)', 'http://e.com/a'],
    ['https://e.com/A_(b), ok', 'https://e.com/A_(b)'],
    ['<https://e.com/a>!', 'https://e.com/a'],
    ['https://e.com/x?q=a==', 'https://e.com/x?q=a=='],
  ]) {
    assert.deepEqual(href(text), [url], text);
    assert.equal(serializeInline(parseInline(text)), text);
  }
  assert.deepEqual(href('[https://e.com/x](https://e.com/y)'), ['https://e.com/y']);
  assert.equal(serializeInline(parseInline('[https://e.com/x](https://e.com/y)')), '[https://e.com/x](https://e.com/y)');
  assert.deepEqual(href('`https://e.com`'), []);
});

test('highlights keep their colour and meaning', () => {
  for (const s of ['a ==b **c**== d', '=={blue}x==', '=={underline red: due}x y==', '=={#00ffaa: see https://e.com}x y==', '==[a](https://e.com)==', '==a===={red}b=='])
    assert.equal(serializeInline(parseInline(s)), s);
  assert.deepEqual(parseInline('=={blue: why}x=='), [{ t: 'hl', spec: 'blue: why', c: [{ t: 'text', v: 'x' }] }]);
  for (const s of ['a == b == c', 'x==1==2', '`==a==`', '\\==a==']) assert.ok(!parseInline(s).some((n) => n.t === 'hl'), s);
  const typed = serializeInline([{ t: 'text', v: '==a==' }]);
  assert.deepEqual(parseInline(typed), [{ t: 'text', v: '==a==' }]);
  const on = setHighlight(parseInline('pay on Friday'), 4, 13, 'green: agreed');
  assert.equal(serializeInline(on), 'pay =={green: agreed}on Friday==');
  assert.deepEqual(highlightAt(on, 6), { spec: 'green: agreed', s: 4, e: 13 });
  assert.equal(serializeInline(setHighlight(on, 4, 13, null)), 'pay on Friday');
});

test('a colour is a name or a hex code; anything else is the meaning', () => {
  assert.deepEqual(hlSpec('blue: why: this'), { color: '#60a5fa', underline: false, note: 'why: this' });
  assert.deepEqual(hlSpec('underline'), { color: 'currentcolor', underline: true, note: '' });
  assert.deepEqual(hlSpec('red underline: due'), { color: '#f87171', underline: true, note: 'due' });
  assert.deepEqual(hlSpec('underline this'), { color: '#facc15', underline: false, note: 'underline this' });
  assert.deepEqual(hlSpec('#0Fa'), { color: '#00ffaa', underline: false, note: '' });
  assert.deepEqual(hlSpec('Important'), { color: '#facc15', underline: false, note: 'Important' });
  const html = numberHighlights('<mark class="hl" style="--hl:#60a5fa" data-note="a &amp; b">x</mark> <mark class="hl" style="--hl:#60a5fa" data-note="a &amp; b">y</mark>', 'T', (n) => n);
  assert.equal(html.match(/data-n="1"/g)?.length, 5);
  assert.ok(html.includes('<q>x</q><span>a & b</span>'));
});

test('the editor links only to the web', () => {
  const hrefs = (nodes: Inline[]): string[] => nodes.flatMap((n) => ('c' in n ? [...(n.t === 'link' ? [n.href] : []), ...hrefs(n.c)] : []));
  for (const s of ['javascript:alert(1)', '[x](javascript:alert(1))', '<javascript:alert(1)>', '[x](data:text/html,x)', '=={blue: javascript:alert(1)}[x](javascript:1)=='])
    assert.deepEqual(hrefs(parseInline(s)), [], s);
  assert.equal(hlSpec('#fff;background:url(x)').color, '#facc15');
  assert.equal(hlSpec('__proto__').color, '#facc15');
});
