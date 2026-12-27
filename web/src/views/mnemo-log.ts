// What Mnemo did, and for whom: a summary, and every action one by one under its own tab. The same
// views as an agent's Activity and Timeline tabs (activity-agent.ts).

import { MNEMO } from '../assistant/api';
import { openMnemoSettings } from '../assistant/chat';
import { $ } from '../dom';
import { t } from '../i18n';
import { mnemoTimelineOn, setMnemoTimeline } from '../router';
import { useActivityStyles } from '../control/activity';
import { onLive } from '../control/feed';
import { systemHeader, useControlStyles, whileVisible } from '../control/ui';
import { pageTabs, wirePageTabs } from '../ui/page-tabs';
import { agentActivityLive, leaveAgentActivity, mountAgentActivity } from './activity-agent';
import { useAgentPageStyles } from './agent-page';

export function renderMnemoLog(): void {
  useControlStyles();
  useAgentPageStyles();
  useActivityStyles();
  const host = $('#view-mnemolog');
  const part = mnemoTimelineOn() ? 'timeline' : 'summary';
  const go = (id: string): void => {
    setMnemoTimeline(id === 'timeline');
    host.scrollTop = 0;
    renderMnemoLog();
  };
  host.innerHTML = `<div class="cc">${systemHeader('logs', t('{mnemo} activity', { mnemo: MNEMO }), t('Everything it did, and who it was for'))}${pageTabs(
    t('Show'),
    [
      ['summary', t('Activity')],
      ['timeline', t('Timeline')],
    ],
    part,
  )}<div class="ap" id="mlBody" style="padding:0"></div></div>`;
  wirePageTabs(host, go);
  mountAgentActivity($('#mlBody'), host, { id: 'mnemo', name: MNEMO, used: true }, { top: () => 0, setup: () => openMnemoSettings(), part, timeline: () => go('timeline') });
  whileVisible(host, () => {
    const off = onLive(agentActivityLive);
    return () => {
      off();
      if (host.classList.contains('hidden')) leaveAgentActivity();
    };
  });
}
