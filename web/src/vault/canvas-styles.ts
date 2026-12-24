// Styles of the Canvas editor (the note drawn the way the reader draws it, editable in place).
// Text looks come from `.vx-prose`; these add the block handles, chips, fields and popups.

import { highlightCSS } from '../ui/highlight';
export const CANVAS_CSS = `${highlightCSS('.cv')}
.cv{position:relative;padding:18px 0 8px;--cv-gut:44px}
.cv-doc.vx-prose{margin-top:0;outline:none;min-height:240px}
.cv-b{position:relative;border-radius:6px}
.cv-b>.cv-t,.cv-b>.cv-li{outline:none}
.cv-t{outline:none;caret-color:var(--accent);min-height:1lh;overflow-wrap:anywhere}
.cv-t:empty::before{content:attr(data-ph);color:var(--text-3,var(--muted));pointer-events:none;opacity:0}
.cv-b.on .cv-t:empty::before,.cv.cv-blank .cv-t:empty::before{opacity:1}
.cv-b>p.cv-t{margin:0 0 .55em}
.cv-b>:is(h1,h2,h3,h4,h5,h6).cv-t{margin-bottom:.4em}
.cv-b:first-child>:is(h1,h2,h3,h4,h5,h6){margin-top:.2em}
.cv-b[data-k=heading]+.cv-b[data-k=heading]>:is(h2,h3,h4){margin-top:.5em}

/* handles: add and move/turn into, beside the block */
.cv-h{position:absolute;inset-inline-start:calc(var(--cv-gut) * -1 - 6px);top:2px;display:flex;gap:0;opacity:0;transition:opacity .14s var(--ease,ease);z-index:1}
.cv-b[data-k=heading]>.cv-h{top:calc(.1em + 4px)}
.cv-b[data-k=heading]:has(>h1)>.cv-h{top:calc(1.9em - 2px)}
.cv-b[data-k=heading]:has(>h2)>.cv-h{top:calc(2em + 2px)}
.cv-b[data-k=heading]:has(>h3)>.cv-h{top:calc(1.7em + 2px)}
.cv-b:first-child[data-k=heading]>.cv-h{top:4px}
.cv-b:hover>.cv-h,.cv-b.on>.cv-h{opacity:1}
.cv-hb{width:24px;height:26px;display:grid;place-items:center;border:0;background:none;color:var(--text-3,var(--muted));border-radius:6px;cursor:pointer;padding:0;touch-action:none}
.cv-hb .vx-i{width:15px;height:15px}
.cv-hb:hover{background:var(--hover);color:var(--fg)}
.cv-grip{cursor:grab}
.cv-dragging{opacity:.4}
.cv-drop{position:absolute;inset-inline:0;height:2px;border-radius:1px;background:var(--accent);pointer-events:none;z-index:3}
.cv-tail{min-height:96px;cursor:text}

/* list items and tasks (one block each, drawn like the reader's lists) */
.cv-li{position:relative;margin:.3em 0;padding-inline-start:calc(1.55em + var(--d,0) * 1.5em);min-height:1lh}
.cv-li>.cv-t{display:block}
.cv-li::before{position:absolute;inset-inline-start:calc(.35em + var(--d,0) * 1.5em);color:var(--text-3,var(--muted))}
.cv-li[data-m=ul]::before{content:"•";font-size:1.1em;line-height:1lh;top:-.05em}
.cv-li[data-m=ul][data-depth="1"]::before{content:"◦"}
.cv-li[data-m=ul][data-depth="2"]::before{content:"▪";font-size:.8em;top:.12em}
.cv-li[data-m=ol]::before{content:attr(data-n);inset-inline-start:calc(var(--d,0) * 1.5em);font-variant-numeric:tabular-nums;font-size:.92em;min-width:1.2em;text-align:end}
.cv-li[data-m=task]{padding-inline-start:calc(1.75em + var(--d,0) * 1.5em)}
.cv-li[data-m=task]>input[type=checkbox]{inset-inline-start:calc(var(--d,0) * 1.5em);cursor:pointer}
.cv-li.done>.cv-t{color:var(--muted);text-decoration:line-through;text-decoration-color:color-mix(in srgb,var(--muted) 60%,transparent)}
.cv-b[data-k=item]+.cv-b:not([data-k=item]){margin-top:.75em}

/* quotes */
.cv-b>blockquote.cv-t{margin:.6em 0 .9em;min-height:1lh}
.cv-callout{border-inline-start-color:var(--accent);background:color-mix(in srgb,var(--accent) 5%,transparent);padding-block:.5em;border-radius:0 8px 8px 0}

/* chips: links to notes, images in text, tags, mentions */
.cv-a{display:inline;border-radius:5px;cursor:pointer;user-select:all;-webkit-user-select:all;white-space:normal}
.cv-a:focus-visible,.cv-a.sel{outline:2px solid var(--accent);outline-offset:1px}
.cv-wl{color:var(--fg);font-weight:550;text-decoration:underline;text-decoration-color:color-mix(in srgb,var(--accent) 55%,transparent);text-underline-offset:3px;
  text-decoration-thickness:1.5px;padding:0 1px}
.cv-wl:hover{background:color-mix(in srgb,var(--accent) 12%,transparent)}
.cv-wl.broken{color:var(--text-2);font-weight:500;text-decoration-style:dashed;text-decoration-thickness:1px;text-decoration-color:var(--line-strong)}
.cv-wl .vx-i{width:.92em;height:.92em;vertical-align:-.12em;margin-inline-end:.28em;color:var(--muted)}
.cv-wl.kb .vx-i{color:#a78bfa}
:root[data-theme=light] .cv-wl.kb .vx-i{color:#7c3aed}
.cv-tag{color:var(--accent-2,var(--accent));font-weight:500;padding:0 .2em;background:color-mix(in srgb,var(--accent) 9%,transparent)}
.cv-at{color:var(--fg);font-weight:600;padding:0 .3em;background:color-mix(in srgb,var(--fg) 7%,transparent)}
.cv-im{display:inline-block;vertical-align:middle;line-height:0}
.cv-im img{max-height:1.6em;width:auto;border-radius:4px}
.cv-im .vx-i{width:1em;height:1em;vertical-align:-.15em;margin-inline-end:.25em}
.cv-im:has(span){line-height:inherit;color:var(--muted);font-size:.9em}
.cv-raw-in{font-family:var(--mono);font-size:.86em;color:var(--text-2);background:color-mix(in srgb,var(--fg) 5%,transparent);border-radius:4px;padding:0 .2em}
.cv-t a[data-href]{cursor:pointer}
.cv-t a[data-href]:hover{text-decoration-color:currentColor;background:color-mix(in srgb,var(--accent) 12%,transparent);border-radius:3px}
.cv-hl{display:flex;flex-direction:column;gap:10px;padding:12px;width:min(280px,calc(100vw - 32px));box-sizing:border-box}
.cv-hl .cv-pop-in{width:100%;box-sizing:border-box}
.cv-hl-k{display:flex;gap:2px;padding:2px;border-radius:9px;background:var(--hover)}
.cv-hl .cv-hl-k button{flex:1;min-height:30px;padding:0 10px;border:0;border-radius:7px;background:none;color:var(--muted);font:inherit;font-size:13px;font-weight:550;cursor:pointer}
.cv-hl .cv-hl-k button[aria-checked=true]{background:var(--panel);color:var(--fg);box-shadow:0 0 0 1px var(--line)}
.cv-hl-k button:focus-visible{outline:2px solid var(--accent);outline-offset:1px}
.cv-hl-c{display:flex;gap:6px;flex-wrap:wrap}
.cv-hl .cv-hl-c button{width:26px;height:26px;min-height:0;padding:0;border:0;border-radius:8px;background:color-mix(in srgb,var(--hl) 62%,transparent);cursor:pointer}
.cv-hl-c button[aria-checked=true]{outline:2px solid var(--fg);outline-offset:2px}
.cv-hl-c button:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.cv-hl-f{display:flex;justify-content:flex-end;gap:8px}
@media (hover:none){.cv-hl .cv-hl-c button{width:34px;height:34px}}

/* code, Markdown and property fields */
.cv-code{position:relative;margin:.9em 0 1.1em;border:1px solid var(--line);border-radius:10px;background:color-mix(in srgb,var(--fg) 3%,transparent)}
.cv-lang{position:absolute;top:6px;inset-inline-end:8px;width:120px;border:0;background:none;color:var(--muted);font:12px var(--mono);text-align:end;padding:2px 4px;border-radius:5px;outline:none}
.cv-lang:focus{background:var(--panel);color:var(--fg);box-shadow:0 0 0 1px var(--line-strong)}
.cv-ta,.cv-raw{display:block;width:100%;box-sizing:border-box;border:0;background:none;color:var(--fg);font:13px/1.65 var(--mono);padding:14px 16px;resize:none;
  outline:none;overflow:hidden;tab-size:2;min-height:3.6em;white-space:pre;overflow-x:auto}
.cv-code .cv-ta{padding-top:16px}
.cv-rawbox{margin:.6em 0 .9em;border:1px dashed var(--line-strong);border-radius:10px}
.cv-rawbox.cv-rawnow{border-style:solid;border-color:var(--accent-line,var(--line-strong))}
.cv-raw-l{font-size:12px;color:var(--muted);padding:8px 16px 0}
.cv-raw{padding-top:6px;white-space:pre-wrap}

.cv-props{margin:0 0 1.4em;padding:10px 0 6px;border-bottom:1px solid var(--line);font-size:.9em}
.cv-props-h{display:flex;align-items:center;gap:8px;color:var(--muted);font-size:12.5px;margin-bottom:6px}
.cv-props-h .vx-i{width:14px;height:14px}
.cv-prow{display:grid;grid-template-columns:minmax(90px,160px) minmax(0,1fr) 30px;gap:8px;align-items:center;min-height:36px;border-radius:8px}
.cv-prow:hover{background:var(--hover)}
.cv-prow input{border:0;background:none;color:var(--fg);font:inherit;padding:6px 8px;border-radius:6px;outline:none;min-width:0}
.cv-prow .cv-pk{color:var(--muted)}
.cv-prow input:focus{background:var(--panel);box-shadow:0 0 0 1px var(--line-strong)}
.cv-px{opacity:0;width:28px;height:28px}
.cv-prow:hover .cv-px,.cv-prow:focus-within .cv-px{opacity:1}
.cv-ptags{display:flex;flex-wrap:wrap;gap:6px;align-items:center;padding:4px 0}
.cv-ptag{display:inline-flex;align-items:center;gap:2px;padding:2px 4px 2px 9px;border-radius:999px;background:color-mix(in srgb,var(--accent) 10%,transparent);
  color:var(--fg);font-size:.92em}
.cv-ptag button{width:20px;height:20px;display:grid;place-items:center;border:0;background:none;color:var(--muted);border-radius:50%;cursor:pointer;padding:0}
.cv-ptag button:hover{background:var(--hover);color:var(--fg)}
.cv-ptag .vx-i{width:12px;height:12px}
.cv-ptags input{flex:1;min-width:90px}
.cv-tb{display:inline-flex;align-items:center;gap:6px;border:0;background:none;color:var(--muted);font:inherit;font-size:12.5px;padding:6px 8px;border-radius:7px;cursor:pointer}
.cv-tb:hover{background:var(--hover);color:var(--fg)}
.cv-tb .vx-i{width:14px;height:14px}

/* tables, images, rules, embedded notes and boards */
.cv-table{margin:1em 0 1.2em}
.cv-table table{margin:0}
.cv-table :is(th,td){outline:none;min-width:72px}
/* The cell being typed in is only tinted: no ring or underline over the table's own lines. */
/* Writing shows a caret, not a ring around the line. */
.vx-page.editing [contenteditable=true]:focus-visible{box-shadow:none;border-radius:0}
.cv-table :is(th,td):is(:focus,:focus-visible){outline:none;box-shadow:none;border-radius:0;background:color-mix(in srgb,var(--accent) 7%,transparent)}
.cv-tbar{display:flex;gap:4px;opacity:0;transition:opacity .14s}
.cv-b:hover .cv-tbar,.cv-b.on .cv-tbar{opacity:1}
.cv-fig{margin:1.1em 0;outline:none;border-radius:12px}
.cv-fig:focus-visible,.cv-fig:focus{box-shadow:0 0 0 2px var(--accent)}
.cv-fig img{display:block}
.cv-cap{margin-top:8px;font-size:.86em;color:var(--muted);outline:none;min-height:1lh}
.cv-cap:empty::before{content:attr(data-ph);opacity:0}
.cv-b.on .cv-cap:empty::before{opacity:.8}
.cv-broken img{display:none}
.cv-rule{padding:.6em 0;outline:none;border-radius:6px}
.cv-rule hr{margin:.4em 0}
.cv-rule:focus{background:var(--hover)}
.cv-embed{display:flex;align-items:center;gap:12px;margin:.9em 0 1.1em;padding:12px 14px;border:1px solid var(--line);border-radius:12px;background:var(--panel);outline:none}
.cv-embed:focus{border-color:var(--accent)}
.cv-embed.broken{border-style:dashed}
.cv-embed-ic{display:grid;place-items:center;width:34px;height:34px;flex:none;border-radius:9px;background:color-mix(in srgb,var(--fg) 6%,transparent);color:var(--text-2)}
.cv-embed.kb .cv-embed-ic{color:#a78bfa}
:root[data-theme=light] .cv-embed.kb .cv-embed-ic{color:#7c3aed}
.cv-embed-ic .vx-i{width:17px;height:17px}
.cv-embed-t{flex:1;min-width:0;display:flex;flex-direction:column;gap:1px}
.cv-embed-t b{font-weight:600;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.cv-embed-t small{color:var(--muted);font-size:12.5px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.cv-embed .btn{display:inline-flex;align-items:center;gap:6px}
.cv-embed .btn .vx-i{width:14px;height:14px}

/* popups: "/" blocks, [[ notes, @ mentions, link field */
.cv-pop{position:absolute;z-index:6;max-height:320px;overflow:auto;width:max-content;max-width:min(340px,100%)}
.cv-pop button{min-height:34px}
.cv-pop button .vx-i{width:16px;height:16px;flex:none;color:var(--muted)}
.cv-pop button span{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.cv-pop button small{color:var(--muted);font-size:11.5px;font-family:var(--mono);max-width:45%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.cv-pop-none{margin:0;padding:8px 10px;color:var(--muted);font-size:13px}
.cv-field,.cv-hl{background:var(--panel);border:1px solid var(--line-strong);border-radius:12px;box-shadow:0 12px 32px rgb(0 0 0/.22)}
.cv-field{display:flex;flex-direction:row;align-items:center;gap:6px;padding:6px;min-width:280px}
.cv-field input,.cv-hl input{flex:1;min-width:0;border:1px solid var(--line);background:var(--bg);color:var(--fg);font:inherit;font-size:13px;padding:7px 9px;border-radius:7px;outline:none}
.cv-field input:focus,.cv-hl input:focus{border-color:var(--accent)}

/* narrow layouts: the handles sit in a gutter inside the page */
@container vxnote (max-width:1099px){.cv{--cv-gut:34px}}
@container vxnote (max-width:760px){
  .cv{padding-inline-start:30px}
  .cv-h{inset-inline-start:-34px;flex-direction:column}
  .cv-h [data-add]{display:none}
  .cv-hb{width:28px;height:30px}
  .cv-prow{grid-template-columns:minmax(72px,110px) minmax(0,1fr) 30px}
  .cv-pop button{min-height:42px;font-size:15px}
  .cv-field{min-width:0;width:calc(100% - 12px);flex-wrap:wrap}
}
/* Phones: fields at 16px, so focusing one does not zoom the page. */
@media (max-width:760px){.cv-lang,.cv-ta,.cv-raw,.cv-prow input,.cv-field input,.cv-hl input{font-size:16px}}
@media (hover:none){
  .cv-b.on>.cv-h{opacity:1}
  .cv-b:not(.on)>.cv-h{opacity:.35}
  .cv-hb{width:32px;height:34px}
  .cv-tbar,.cv-px{opacity:1}
}
/* Tablets: one touch-size handle fits the gutter; "/" and Enter add blocks. */
@media (min-width:761px) and (max-width:1099px) and (hover:none){.cv-h [data-add]{display:none}}
@media (prefers-reduced-motion:reduce){.cv-h,.cv-tbar{transition:none}}
`;
