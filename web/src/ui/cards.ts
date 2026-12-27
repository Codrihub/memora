// Settings that hold several of one thing (providers, models, webhooks, schedules) show each as a
// card: what it is, a few labelled facts, and its actions on a line of their own.

/** A small label over its value. */
export const fact = (label: string, value: string): string => `<span><small>${label}</small><b>${value}</b></span>`;

/** A heading on the page itself, with what it is about and its button. */
export const head = (title: string, text: string, button = ''): string => `<div class="mp-head"><div><h3>${title}</h3><p>${text}</p></div>${button}</div>`;

/** A dot and a word for how something is doing. */
export const stateHTML = (tone: 'ok' | 'warn' | 'off', text: string): string => `<span class="mp-st ${tone}">${text}</span>`;

export const CARDS_CSS = `
.mp-sec{display:flex;flex-direction:column;gap:16px}
.mp-sec+.mp-sec{margin-top:24px;padding-top:32px;border-top:1px solid var(--line)}
.mp-head{display:flex;align-items:flex-start;justify-content:space-between;gap:24px;margin-top:8px}
.mp-head h3{margin:0;font-size:17px;font-weight:600;letter-spacing:-.01em;color:var(--fg)}
.mp-head p{margin:5px 0 0;max-width:62ch;font-size:13.5px;line-height:1.55;color:var(--muted)}
.mp-head .btn{flex:none}
.mp-none{margin:0;padding:28px 24px;border:1px dashed var(--line-strong);border-radius:14px;font-size:13.5px;text-align:center;color:var(--muted)}
.mp-grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(min(100%,340px),1fr));gap:16px}
.mp-card{display:flex;flex-direction:column;gap:18px;min-width:0;padding:20px;border:1px solid var(--line);border-radius:14px;background:var(--surface-1)}
.mp-card header{display:flex;align-items:center;gap:14px}
.mp-card.off>:is(header>:not(.cc-sw),.mp-facts){opacity:.6}
.mp-t{flex:1;min-width:0;display:flex;flex-direction:column;gap:3px;line-height:1.35}
.mp-t b{font-size:15px;font-weight:600;color:var(--fg);overflow-wrap:anywhere}
.mp-t small{font-size:13px;color:var(--muted)}
.mp-facts{display:grid;grid-template-columns:auto auto minmax(0,1fr);gap:14px 28px}
.mp-facts>span{display:flex;flex-direction:column;gap:3px;min-width:0}
.mp-facts small{font-size:12.5px;color:var(--muted)}
.mp-facts b{font-size:14px;font-weight:560;color:var(--fg);font-variant-numeric:tabular-nums;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mp-facts em{margin-inline-start:8px;font-style:normal;font-size:12.5px;font-weight:400;color:var(--muted)}
.mp-facts.pair{grid-template-columns:repeat(2,minmax(0,1fr))}
.mp-card footer{display:flex;align-items:flex-start;gap:8px;margin-top:auto;padding-top:16px;border-top:1px solid var(--line)}
.mp-card footer>div{flex:1;min-width:0;display:flex;flex-wrap:wrap;gap:8px}
.mp-st{display:inline-flex;align-items:center;gap:7px;flex:none;font-size:13px;font-weight:550;color:var(--text-2,var(--fg))}
.mp-st::before{content:"";width:7px;height:7px;border-radius:50%;background:var(--text-3,var(--muted))}
.mp-st.ok::before{background:var(--ok,#10b981)}
.mp-st.warn::before{background:var(--warn,#d97706)}
.mp-warn{font-style:normal;color:var(--warn,#d97706)}
.mp-say{margin:0;font-size:13px;line-height:1.55;color:var(--text-2,var(--fg));overflow-wrap:anywhere}
.mp-form{display:flex;flex-direction:column;gap:18px}
.mp-form>:empty{display:none}
.mp-form .ui-fld{margin:0}
.mp-form .ui-input{height:44px}
.mp-form textarea.ui-input{height:auto;min-height:110px;padding:11px 12px;font:inherit;font-size:14px;line-height:1.5;resize:vertical}
.mp-form .ui-sel{width:100%;max-width:none;height:44px}
.mp-two{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:18px}
.mp-opts{display:flex;flex-direction:column;gap:2px}
.mp-opts label{display:flex;gap:10px;align-items:flex-start;padding:8px 0;font-size:14px;line-height:1.45;color:var(--fg);cursor:pointer}
.mp-opts input{flex:none;width:18px;height:18px;margin:1px 0 0;accent-color:var(--fg)}
.mp-opts small{display:block;margin-top:2px;font-size:12.5px;color:var(--muted)}
@media (max-width:760px){
  .mp-head{gap:14px}
  .mp-card{padding:18px 16px}
  .mp-two{grid-template-columns:minmax(0,1fr)}
  .mp-form :is(.ui-input,textarea.ui-input){font-size:16px}
}
@media (max-width:460px){.mp-head{flex-direction:column}}
`;
