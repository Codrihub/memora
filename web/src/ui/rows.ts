// Lists of things on a page of their own (models, providers, what needs the owner, changes from
// outside): one under the other in one frame, a line between them, never side by side.

export const ROWS_CSS = `
.ml{list-style:none;margin:0;padding:0;border:1px solid var(--line);border-radius:14px;background:var(--surface-1)}
.ml-r{display:grid;align-items:center;gap:4px 14px;min-width:0;padding:14px 18px}
.ml-r+.ml-r{border-top:1px solid var(--line)}
.ml-t{min-width:0;display:flex;flex-direction:column;gap:3px;line-height:1.35}
.ml-t b{font-size:14.5px;font-weight:600;color:var(--fg);overflow-wrap:anywhere}
.ml-t small{font-size:12.5px;color:var(--muted);overflow-wrap:anywhere}
.ml-acts{display:flex;align-items:center;justify-content:flex-end;gap:8px}
/* A heading over a list, with its count and what can be done with all of it. */
.ml-g{display:flex;align-items:center;gap:9px;min-height:36px;margin:28px 0 8px;padding-inline:4px}
.ml-g h2{display:flex;align-items:center;gap:9px;min-width:0;margin:0;font-size:14.5px;font-weight:600;color:var(--fg)}
.ml-g h2 span{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.ml-g small{flex:none;font-size:13px;color:var(--muted);font-variant-numeric:tabular-nums}
.ml-g .btn{margin-inline-start:auto;flex:none}
.ml-none{margin:0;padding:44px 24px;border:1px dashed var(--line-strong);border-radius:14px;font-size:14px;text-align:center;color:var(--muted)}
.ml-more{display:flex;margin:12px auto 0}
.ml-page{max-width:920px;margin:0 auto}
.ml-page .ml-back{display:inline-flex;align-items:center;gap:6px;height:32px;margin:0 0 10px -6px;padding:0 10px 0 6px;border-radius:8px;font-size:13.5px;font-weight:500;color:var(--muted);text-decoration:none}
.ml-page .ml-back:hover{color:var(--fg);background:var(--hover)}
.ml-page .ml-back .i{width:16px;height:16px}
[dir=rtl] .ml-page .ml-back .i{transform:scaleX(-1)}
@media (max-width:760px){.ml-r{padding:14px 16px}.ml-page .ml-back{height:40px}}
`;
