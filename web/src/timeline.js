// Codebar FR-1 第 1 层事件流时间线: 色标行 + 连续折叠 + 组合过滤器。
// 特殊行: 交互确认卡片（原样保留）、prompt 气泡、生命周期居中线（D7）。

import { extractEventView } from './pipeline.js';
import { eventColor, statusBadge } from './colors.js';
import { groupEvents, applyFilters, pairToolEvents, POST_PAIR_EVENTS } from './timeline-model.js';
import { buildInteractionCard } from './interaction.js';
import { escapeHtml, formatTime, capText } from './util.js';
import { h, textEl } from './ui.js';

const isAndroid = import.meta.env.MODE === 'android';
const clickableTag = isAndroid ? 'button' : 'div';

const TIME_RANGES = [
  { value: 0, label: '全部时间' },
  { value: 300, label: '最近 5 分钟' },
  { value: 1800, label: '最近 30 分钟' },
  { value: 3600, label: '最近 1 小时' },
];

export function createTimeline({ container, filterBar, serverNow, onSelectEvent, onRender }) {
  let records = [];           // EventRecord[]
  let segments = [];          // 最近一次渲染的段（增量 append 用）
  const expandedGroups = new Set();
  const filters = { denyOnly: false, tool: '', keyword: '', timeRangeSecs: 0 };

  // ---- 过滤器（FR-1.5） ----
  filterBar.innerHTML = `
    <label class="f-check"><input type="checkbox" id="f-deny" /> 只看 deny / block</label>
    <input type="text" id="f-tool" class="f-input" placeholder="tool 名称" aria-label="工具名称" />
    <input type="text" id="f-kw" class="f-input f-kw" placeholder="路径 / 命令关键词" aria-label="路径或命令关键词" />
    <select id="f-time" class="f-input" aria-label="时间范围">
      ${TIME_RANGES.map((r) => `<option value="${r.value}">${r.label}</option>`).join('')}
    </select>
    <span id="f-count" class="f-count"></span>
  `;
  const $deny = filterBar.querySelector('#f-deny');
  const $tool = filterBar.querySelector('#f-tool');
  const $kw = filterBar.querySelector('#f-kw');
  const $time = filterBar.querySelector('#f-time');
  const $count = filterBar.querySelector('#f-count');

  const readFilters = () => {
    filters.denyOnly = $deny.checked;
    filters.tool = $tool.value;
    filters.keyword = $kw.value;
    filters.timeRangeSecs = Number($time.value) || 0;
  };
  for (const el of [$deny, $tool, $kw, $time]) {
    el.addEventListener('change', () => { readFilters(); render(); });
  }
  // 输入防抖
  let debounceTimer = null;
  for (const el of [$tool, $kw]) {
    el.addEventListener('input', () => {
      clearTimeout(debounceTimer);
      debounceTimer = setTimeout(() => { readFilters(); render(); }, 150);
    });
  }

  // FR-1.6: 视图流先经 Pre/Post 配对，PostToolUse 并入对应 PreToolUse 行
  const views = () => pairToolEvents(records.map((ev) => extractEventView(ev)));
  const filtered = () => {
    const nowMs = serverNow();
    return applyFilters(views(), { ...filters, nowMs });
  };

  function updateCount(shownCount = null) {
    const shown = shownCount ?? filtered().length;
    $count.textContent = filters.denyOnly || filters.tool || filters.keyword || filters.timeRangeSecs
      ? `${shown} / ${records.length} 条` : '';
  }

  // ---- 行构建 ----
  // P0 防线: 单行构建失败（畸形 interaction/载荷）不拖垮整个时间线渲染，
  // 用一行错误占位替代，其余行照常呈现。
  function safeBuild(build, ...args) {
    try {
      return build(...args);
    } catch (err) {
      console.error('[timeline] 单行渲染失败，已降级:', err);
      const row = h('div', 'tl-row c-deny');
      row.textContent = '⚠ 单条事件渲染失败，已跳过（详情见控制台）';
      return row;
    }
  }

  function openDetails(row, view, ev) {
    if (isAndroid) {
      row.setAttribute('aria-haspopup', 'dialog');
      row.setAttribute('aria-controls', 'event-dialog');
    }
    row.addEventListener('click', () => {
      if (isAndroid) row.focus({ preventScroll: true });
      onSelectEvent(view, ev);
    });
  }

  function buildRow(view, ev) {
    const row = h(clickableTag, 'tl-row');
    row.setAttribute('data-event-id', view.id);
    const color = eventColor(view);
    row.classList.add(color.cls);
    if (view.pending) row.classList.add('pending');

    row.appendChild(textEl('span', 'tl-time', formatTime(view.timestamp)));
    row.appendChild(textEl('span', `tl-marker ${color.cls}`, color.marker));
    row.appendChild(textEl('span', 'ev-tag', view.hookEvent));
    if (view.toolName) row.appendChild(textEl('span', 'ev-tag tool', view.toolName));
    if (view.post) row.appendChild(textEl('span', 'ev-tag sub', '↳ 已完成'));
    row.appendChild(textEl('span', 'tl-summary', view.summary || ''));
    const badge = statusBadge(view);
    if (badge) row.appendChild(textEl('span', `tl-badge b-${badge.toLowerCase()}`, badge));

    openDetails(row, view, ev);
    return row;
  }

  function buildPromptRow(view) {
    const row = h('div', 'bubble-row align-right');
    row.setAttribute('data-event-id', view.id);
    // 锚点标记: 悬浮导航条凭此在用户提问之间跳转（scroll-nav.js）
    row.setAttribute('data-anchor', 'prompt');
    row.innerHTML = `
      <div class="bubble">
        <div class="bubble-head">
          <div class="bubble-tags"><span class="ev-tag user">${escapeHtml(view.hookEvent)}</span></div>
          <span class="bubble-time">${formatTime(view.timestamp)}</span>
        </div>
        <div class="bubble-summary">${escapeHtml(capText(view.summary || String(view.raw?.prompt ?? '')))}</div>
      </div>`;
    return row;
  }

  function buildLifecycleRow(view) {
    const row = h('div', 'bubble-row align-center');
    row.setAttribute('data-event-id', view.id);
    const color = eventColor(view);
    row.innerHTML = `
      <div class="bubble">
        <span class="tl-marker ${color.cls}" style="margin-right:8px;">${color.marker}</span>
        <span class="ev-tag" style="margin-right:8px;">${escapeHtml(view.hookEvent)}</span>
        <span>${escapeHtml(capText(view.summary || '', 2000))}</span>
        <span class="bubble-time" style="margin-left:10px;">${formatTime(view.timestamp)}</span>
      </div>`;
    return row;
  }

  // 优先级 2/3: 模型叙事气泡 —— Stop 结论（last_assistant_message）与
  // transcript 增量叙事（AssistantNarrative）共用，借鉴 ccglass 的 assistant 行。
  function buildAssistantRow(view) {
    const row = h(clickableTag, 'bubble-row align-left');
    row.setAttribute('data-event-id', view.id);
    const isConclusion = view.kind === 'lifecycle';
    const tag = isConclusion
      ? `✎ ${escapeHtml(view.hookEvent)} · 模型结论`
      : '✎ 模型发言';
    row.innerHTML = `
      <span class="bubble assistant">
        <span class="bubble-head">
          <span class="bubble-tags"><span class="ev-tag assistant">${tag}</span></span>
          <span class="bubble-time">${formatTime(view.timestamp)}</span>
        </span>
        <span class="bubble-summary">${escapeHtml(capText(view.assistantMessage || view.summary || ''))}</span>
      </span>`;
    openDetails(row, view);
    return row;
  }

  function buildNode(view, ev) {
    if (view.interaction) {
      const row = h('div', 'bubble-row card-row');
      row.setAttribute('data-event-id', view.id);
      row.appendChild(buildInteractionCard(ev, { serverNow }));
      return row;
    }
    if (view.kind === 'assistant') return buildAssistantRow(view);
    if (view.kind === 'prompt') return buildPromptRow(view);
    if (view.kind === 'lifecycle' && view.assistantMessage) return buildAssistantRow(view);
    if (view.kind === 'lifecycle') return buildLifecycleRow(view);
    return buildRow(view, ev);
  }

  function buildGroup(seg, byId) {
    const el = h('div', 'tl-group');
    el.setAttribute('data-group-key', seg.key);
    const color = eventColor(seg.events[0]);
    const head = h(clickableTag, 'tl-group-head');
    head.classList.add(color.cls);
    head.appendChild(textEl('span', `tl-marker ${color.cls}`, color.marker));
    const label = textEl('span', 'tl-group-label', `${seg.events[0].toolName || seg.events[0].hookEvent} × ${seg.count}`);
    head.appendChild(label);
    head.appendChild(textEl('span', 'tl-group-hint', '点击展开'));

    const body = h('div', 'tl-group-body');
    body.hidden = !expandedGroups.has(seg.key);
    function updateGroupToggle() {
      head.querySelector('.tl-group-hint').textContent = body.hidden ? '点击展开' : '点击收起';
      if (isAndroid) head.setAttribute('aria-expanded', String(!body.hidden));
    }
    updateGroupToggle();

    head.addEventListener('click', () => {
      body.hidden = !body.hidden;
      if (body.hidden) expandedGroups.delete(seg.key);
      else expandedGroups.add(seg.key);
      updateGroupToggle();
      if (isAndroid) onRender?.();
    });

    for (const view of seg.events) {
      const ev = byId.get(view.id);
      if (ev) body.appendChild(buildRow(view, ev));
    }
    el.append(head, body);
    return el;
  }

  // ---- 渲染 ----
  function render() {
    try {
      const list = filtered();
      container.innerHTML = '';
      segments = groupEvents(list);
      // id -> record 一次建表，避免逐行 records.find 的 O(n²)
      const byId = new Map(records.map((r) => [r.id, r]));
      for (const seg of segments) {
        if (seg.type === 'group') {
          container.appendChild(safeBuild(buildGroup, seg, byId));
        } else {
          const ev = byId.get(seg.view.id);
          if (ev) container.appendChild(safeBuild(buildNode, seg.view, ev));
        }
      }
      if (list.length === 0) {
        container.appendChild(textEl('div', 'tl-empty', records.length === 0 ? '暂无事件' : '当前过滤器无匹配事件'));
      }
      updateCount(list.length);
    } catch (err) {
      // P0 最后一道防线: 整体渲染异常时降级为错误空态，不留半空白 DOM
      console.error('[timeline] 渲染异常，已降级为空态:', err);
      container.innerHTML = '';
      container.appendChild(textEl('div', 'tl-empty', '⚠ 时间线渲染异常，本次渲染已中止（详情见控制台）'));
    }
    if (onRender) onRender();
  }

  // ---- 增量更新（保持待确认卡片输入状态不被整体重绘破坏） ----
  function appendEvent(ev) {
    if (!ev || typeof ev !== 'object') return; // P0: 畸形 SSE 事件静默丢弃
    records.push(ev);
    const rawView = extractEventView(ev);

    // FR-1.6: PostToolUse/PostToolUseFailure/tool_result 到达时并入匹配的
    // PreToolUse 行（重绘该行呈现完成状态），不独立成行；
    // 找不到匹配 Pre（服务重启等）则落入常规路径独立成行（NFR-5 兜底）。
    if (!rawView.interaction && rawView.toolUseId && POST_PAIR_EVENTS.has(rawView.hookEvent)) {
      const paired = pairToolEvents(records.map((r) => extractEventView(r)));
      const mergedPre = paired.find((v) => v.toolUseId === rawView.toolUseId && v.post);
      if (mergedPre) {
        const preEv = records.find((r) => r.id === mergedPre.id);
        if (preEv) replaceEvent(preEv);
        return;
      }
    }

    // 单条视图过一遍配对：未决 PreToolUse 由此获得 pending 标记（RUN 徽标）
    const view = pairToolEvents([rawView])[0];
    if (!applyFilters([view], { ...filters, nowMs: serverNow() }).length) {
      updateCount();
      return;
    }
    const last = segments[segments.length - 1];
    const key = `${view.hookEvent}::${view.toolName || ''}`;
    const groupable = !view.interaction && (view.kind === 'tool' || view.kind === 'other' || view.kind === 'notification');

    if (groupable && last && last.key === key) {
      last.events.push(view);
      last.count = last.events.length;
      if (last.type === 'group') {
        const groupEl = container.querySelector(`[data-group-key="${CSS.escape(key)}"]`);
        if (groupEl) {
          groupEl.querySelector('.tl-group-label').textContent = `${view.toolName || view.hookEvent} × ${last.count}`;
          if (expandedGroups.has(key)) {
            groupEl.querySelector('.tl-group-body').appendChild(safeBuild(buildRow, view, ev));
          }
        }
      } else if (last.count >= 3) {
        // 单行集合升级为折叠组: 移除旧单行 DOM，重建组
        for (const v of last.events.slice(0, -1)) {
          container.querySelector(`[data-event-id="${CSS.escape(v.id)}"]`)?.remove();
        }
        last.type = 'group';
        const byId = new Map(records.map((r) => [r.id, r]));
        const el = safeBuild(buildGroup, last, byId);
        el.setAttribute('data-group-key', key);
        container.appendChild(el);
        if (!expandedGroups.has(key)) expandedGroups.delete(key);
      } else {
        container.appendChild(safeBuild(buildRow, view, ev));
      }
      return;
    }

    const seg = groupable
      ? { type: 'single-run', key, count: 1, events: [view] }
      : { type: 'single', view };
    segments.push(seg);
    if (groupable) {
      const el = safeBuild(buildRow, view, ev);
      el.setAttribute('data-group-key-run', key);
      container.appendChild(el);
    } else {
      container.appendChild(safeBuild(buildNode, view, ev));
    }
  }

  function replaceEvent(ev) {
    const old = container.querySelector(`[data-event-id="${CSS.escape(ev.id)}"]`);
    if (!old) { render(); return; }
    // 用配对后的完整视图重绘（FR-1.6: Post 回填后 Pre 行需呈现完成/错误状态）
    const paired = pairToolEvents(records.map((r) => extractEventView(r)));
    const view = paired.find((v) => v.id === ev.id) || extractEventView(ev);
    const next = safeBuild(buildNode, view, ev);
    old.replaceWith(next);
    // interaction / 配对状态变化影响徽标，轻量刷新计数
    updateCount();
  }

  function setEvents(list) {
    records = Array.isArray(list) ? [...list] : [];
    render();
  }

  return { setEvents, appendEvent, replaceEvent, render };
}
