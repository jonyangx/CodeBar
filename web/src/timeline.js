// Codebar FR-1 第 1 层事件流时间线: 色标行 + 连续折叠 + 组合过滤器。
// 特殊行: 交互确认卡片（原样保留）、prompt 气泡、生命周期居中线（D7）。

import { extractEventView } from './pipeline.js';
import { eventColor, statusBadge } from './colors.js';
import { groupEvents, applyFilters } from './timeline-model.js';
import { buildInteractionCard } from './interaction.js';
import { escapeHtml, formatTime } from './util.js';
import { h, textEl } from './ui.js';

const TIME_RANGES = [
  { value: 0, label: '全部时间' },
  { value: 300, label: '最近 5 分钟' },
  { value: 1800, label: '最近 30 分钟' },
  { value: 3600, label: '最近 1 小时' },
];

export function createTimeline({ container, filterBar, serverNow, onSelectEvent }) {
  let records = [];           // EventRecord[]
  let segments = [];          // 最近一次渲染的段（增量 append 用）
  const expandedGroups = new Set();
  const filters = { denyOnly: false, tool: '', keyword: '', timeRangeSecs: 0 };

  // ---- 过滤器（FR-1.5） ----
  filterBar.innerHTML = `
    <label class="f-check"><input type="checkbox" id="f-deny" /> 只看 deny / block</label>
    <input type="text" id="f-tool" class="f-input" placeholder="tool 名称" />
    <input type="text" id="f-kw" class="f-input f-kw" placeholder="路径 / 命令关键词" />
    <select id="f-time" class="f-input">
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

  const views = () => records.map((ev) => extractEventView(ev));
  const filtered = () => {
    const nowMs = serverNow();
    return applyFilters(views(), { ...filters, nowMs });
  };

  function updateCount() {
    const shown = filtered().length;
    $count.textContent = filters.denyOnly || filters.tool || filters.keyword || filters.timeRangeSecs
      ? `${shown} / ${records.length} 条` : '';
  }

  // ---- 行构建 ----
  function buildRow(view, ev) {
    const row = h('div', 'tl-row');
    row.setAttribute('data-event-id', view.id);
    const color = eventColor(view);
    row.classList.add(color.cls);

    row.appendChild(textEl('span', 'tl-time', formatTime(view.timestamp)));
    row.appendChild(textEl('span', `tl-marker ${color.cls}`, color.marker));
    row.appendChild(textEl('span', 'ev-tag', view.hookEvent));
    if (view.toolName) row.appendChild(textEl('span', 'ev-tag tool', view.toolName));
    row.appendChild(textEl('span', 'tl-summary', view.summary || ''));
    const badge = statusBadge(view);
    if (badge) row.appendChild(textEl('span', `tl-badge b-${badge.toLowerCase()}`, badge));

    row.addEventListener('click', () => onSelectEvent(view, ev));
    return row;
  }

  function buildPromptRow(view) {
    const row = h('div', 'bubble-row align-right');
    row.setAttribute('data-event-id', view.id);
    row.innerHTML = `
      <div class="bubble">
        <div class="bubble-head">
          <div class="bubble-tags"><span class="ev-tag user">${escapeHtml(view.hookEvent)}</span></div>
          <span class="bubble-time">${formatTime(view.timestamp)}</span>
        </div>
        <div class="bubble-summary">${escapeHtml(view.summary || String(view.raw?.prompt ?? ''))}</div>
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
        <span>${escapeHtml(view.summary || '')}</span>
        <span class="bubble-time" style="margin-left:10px;">${formatTime(view.timestamp)}</span>
      </div>`;
    return row;
  }

  function buildNode(view, ev) {
    if (view.interaction) {
      const row = h('div', 'bubble-row card-row');
      row.setAttribute('data-event-id', view.id);
      row.appendChild(buildInteractionCard(ev, { serverNow }));
      return row;
    }
    if (view.kind === 'prompt') return buildPromptRow(view);
    if (view.kind === 'lifecycle') return buildLifecycleRow(view);
    return buildRow(view, ev);
  }

  function buildGroup(seg) {
    const el = h('div', 'tl-group');
    el.setAttribute('data-group-key', seg.key);
    const color = eventColor(seg.events[0]);
    const head = h('div', 'tl-group-head');
    head.classList.add(color.cls);
    head.appendChild(textEl('span', `tl-marker ${color.cls}`, color.marker));
    const label = textEl('span', 'tl-group-label', `${seg.events[0].toolName || seg.events[0].hookEvent} × ${seg.count}`);
    head.appendChild(label);
    head.appendChild(textEl('span', 'tl-group-hint', '点击展开'));

    const body = h('div', 'tl-group-body');
    body.hidden = !expandedGroups.has(seg.key);
    head.querySelector('.tl-group-hint').textContent = body.hidden ? '点击展开' : '点击收起';

    head.addEventListener('click', () => {
      body.hidden = !body.hidden;
      if (body.hidden) expandedGroups.delete(seg.key);
      else expandedGroups.add(seg.key);
      head.querySelector('.tl-group-hint').textContent = body.hidden ? '点击展开' : '点击收起';
    });

    for (const view of seg.events) {
      const ev = records.find((r) => r.id === view.id);
      if (ev) body.appendChild(buildRow(view, ev));
    }
    el.append(head, body);
    return el;
  }

  // ---- 渲染 ----
  function render() {
    const list = filtered();
    container.innerHTML = '';
    segments = groupEvents(list);
    for (const seg of segments) {
      if (seg.type === 'group') {
        container.appendChild(buildGroup(seg));
      } else {
        const ev = records.find((r) => r.id === seg.view.id);
        if (ev) container.appendChild(buildNode(seg.view, ev));
      }
    }
    if (list.length === 0) {
      container.appendChild(textEl('div', 'tl-empty', records.length === 0 ? '暂无事件' : '当前过滤器无匹配事件'));
    }
    updateCount();
  }

  // ---- 增量更新（保持待确认卡片输入状态不被整体重绘破坏） ----
  function appendEvent(ev) {
    const view = extractEventView(ev);
    records.push(ev);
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
            groupEl.querySelector('.tl-group-body').appendChild(buildRow(view, ev));
          }
        }
      } else if (last.count >= 3) {
        // 单行集合升级为折叠组: 移除旧单行 DOM，重建组
        for (const v of last.events.slice(0, -1)) {
          container.querySelector(`[data-event-id="${CSS.escape(v.id)}"]`)?.remove();
        }
        last.type = 'group';
        const el = buildGroup(last);
        el.setAttribute('data-group-key', key);
        container.appendChild(el);
        if (!expandedGroups.has(key)) expandedGroups.delete(key);
      } else {
        container.appendChild(buildRow(view, ev));
      }
      return;
    }

    const seg = groupable
      ? { type: 'single-run', key, count: 1, events: [view] }
      : { type: 'single', view };
    segments.push(seg);
    if (groupable) {
      const el = buildRow(view, ev);
      el.setAttribute('data-group-key-run', key);
      container.appendChild(el);
    } else {
      container.appendChild(buildNode(view, ev));
    }
  }

  function replaceEvent(ev) {
    const old = container.querySelector(`[data-event-id="${CSS.escape(ev.id)}"]`);
    const view = extractEventView(ev);
    if (!old) { render(); return; }
    const next = buildNode(view, ev);
    old.replaceWith(next);
    // interaction 状态变化影响徽标，轻量刷新计数
    updateCount();
  }

  function setEvents(list) {
    records = Array.isArray(list) ? [...list] : [];
    render();
  }

  return { setEvents, appendEvent, replaceEvent, render };
}
