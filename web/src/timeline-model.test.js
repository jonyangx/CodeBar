import { describe, it, expect } from 'vitest';
// BRD-002 FR-1.4 连续同类折叠 + FR-1.5 组合过滤器
import { groupEvents, applyFilters } from './timeline-model.js';

function row(i, overrides = {}) {
  return {
    id: `e${i}`,
    hookEvent: 'PostToolUse',
    toolName: 'Read',
    kind: 'tool',
    decision: null,
    isError: false,
    interaction: null,
    summary: `read file ${i}`,
    timestamp: 1700000000000 + i * 1000,
    raw: {},
    ...overrides,
  };
}

describe('groupEvents (FR-1.4)', () => {
  it('连续 10 条同类事件折叠为一段 ×10（AC-6）', () => {
    const events = Array.from({ length: 10 }, (_, i) => row(i));
    const segs = groupEvents(events);
    expect(segs).toHaveLength(1);
    expect(segs[0].type).toBe('group');
    expect(segs[0].count).toBe(10);
    expect(segs[0].events).toHaveLength(10);
  });

  it('低于阈值的连续同类不折叠', () => {
    const segs = groupEvents([row(1), row(2)]);
    expect(segs.every((s) => s.type === 'single')).toBe(true);
  });

  it('被不同事件打断后重新分段', () => {
    const segs = groupEvents([
      row(1),
      row(2),
      row(3),
      row(4, { toolName: 'Bash' }),
      row(5),
      row(6),
      row(7),
    ]);
    expect(segs.filter((s) => s.type === 'group')).toHaveLength(2);
  });

  it('交互确认卡片事件永不折叠（保留可操作卡片）', () => {
    const segs = groupEvents([
      row(1, { interaction: { status: 'pending' } }),
      row(2, { interaction: { status: 'pending' } }),
      row(3, { interaction: { status: 'pending' } }),
      row(4, { interaction: { status: 'pending' } }),
    ]);
    expect(segs.every((s) => s.type === 'single')).toBe(true);
  });

  it('prompt / lifecycle 等特殊行不参与折叠', () => {
    const segs = groupEvents([
      row(1, { kind: 'prompt', hookEvent: 'UserPromptSubmit', toolName: null }),
      row(2, { kind: 'prompt', hookEvent: 'UserPromptSubmit', toolName: null }),
      row(3, { kind: 'prompt', hookEvent: 'UserPromptSubmit', toolName: null }),
      row(4, { kind: 'prompt', hookEvent: 'UserPromptSubmit', toolName: null }),
    ]);
    expect(segs.every((s) => s.type === 'single')).toBe(true);
  });
});

describe('applyFilters (FR-1.5 / AC-7)', () => {
  const events = [
    row(1, { toolName: 'Bash', decision: { verdict: 'deny' }, summary: 'rm -rf /tmp' }),
    row(2, { toolName: 'Bash', summary: 'ls -la /workspace' }),
    row(3, { toolName: 'Read', summary: 'src/main.rs' }),
    row(4, { toolName: 'Edit', isError: true, summary: 'write failed' }),
    row(5, { toolName: 'Grep', summary: 'pattern in /docs' }),
  ];

  it('只看 deny 仅保留 deny 决策行', () => {
    const out = applyFilters(events, { denyOnly: true });
    expect(out.map((e) => e.id)).toEqual(['e1']);
  });

  it('tool 过滤器大小写不敏感子串匹配', () => {
    const out = applyFilters(events, { tool: 'bas' });
    expect(out.map((e) => e.id)).toEqual(['e1', 'e2']);
  });

  it('关键词匹配 summary', () => {
    const out = applyFilters(events, { keyword: '/tmp' });
    expect(out.map((e) => e.id)).toEqual(['e1']);
  });

  it('时间范围排除旧事件', () => {
    const now = events[4].timestamp;
    const out = applyFilters(events, { timeRangeSecs: 2, nowMs: now });
    expect(out.map((e) => e.id)).toEqual(['e3', 'e4', 'e5']);
  });

  it('组合过滤 deny + Bash（AC-7）', () => {
    const out = applyFilters(events, { denyOnly: true, tool: 'Bash' });
    expect(out.map((e) => e.id)).toEqual(['e1']);
  });

  it('空过滤器返回全部', () => {
    expect(applyFilters(events, {})).toHaveLength(5);
  });
});

// ============================================================================
// FR-1.6 Pre/Post 配对（优先级 1）+ 配对后关键词检索
// ============================================================================

import { pairToolEvents } from './timeline-model.js';

function toolView(i, hookEvent, toolUseId, overrides = {}) {
  return row(i, {
    hookEvent,
    toolName: 'Bash',
    toolUseId,
    summary: `${hookEvent} bash`,
    raw: {},
    ...overrides,
  });
}

describe('pairToolEvents (FR-1.6 优先级 1)', () => {
  it('同 tool_use_id 的 Pre/Post 合并为单行，Post 内嵌不独立成行', () => {
    const out = pairToolEvents([
      toolView(1, 'PreToolUse', 'call-1'),
      toolView(2, 'PostToolUse', 'call-1'),
    ]);
    expect(out).toHaveLength(1);
    expect(out[0].id).toBe('e1');
    expect(out[0].pending).toBe(false);
    expect(out[0].post?.id).toBe('e2');
  });

  it('未回填的 PreToolUse 标记 pending（RUN 徽标依据）', () => {
    const out = pairToolEvents([toolView(1, 'PreToolUse', 'call-1')]);
    expect(out).toHaveLength(1);
    expect(out[0].pending).toBe(true);
    expect(out[0].post).toBeNull();
  });

  it('PostToolUseFailure 并入 Pre 并传播错误状态', () => {
    const out = pairToolEvents([
      toolView(1, 'PreToolUse', 'call-1'),
      toolView(2, 'PostToolUseFailure', 'call-1', { isError: true, errorText: 'exit 1' }),
    ]);
    expect(out).toHaveLength(1);
    expect(out[0].isError).toBe(true);
    expect(out[0].errorText).toBe('exit 1');
    expect(out[0].post?.hookEvent).toBe('PostToolUseFailure');
  });

  it('找不到匹配 Pre 的 Post 独立成行（NFR-5 兜底）', () => {
    const out = pairToolEvents([toolView(1, 'PostToolUse', 'orphan')]);
    expect(out).toHaveLength(1);
    expect(out[0].post).toBeUndefined();
    expect(out[0].pending).toBeUndefined();
  });

  it('Pi tool_call/tool_result 凭归一化 toolUseId 同样配对', () => {
    const out = pairToolEvents([
      toolView(1, 'tool_call', 'pi-call-9'),
      toolView(2, 'tool_result', 'pi-call-9'),
    ]);
    expect(out).toHaveLength(1);
    expect(out[0].hookEvent).toBe('tool_call');
    expect(out[0].post?.hookEvent).toBe('tool_result');
  });

  it('连续两对调用产生两行；无 toolUseId 的事件原样穿透', () => {
    const out = pairToolEvents([
      toolView(1, 'PreToolUse', 'a'),
      toolView(2, 'PostToolUse', 'a'),
      toolView(3, 'PreToolUse', 'b'),
      toolView(4, 'PostToolUse', 'b'),
      row(5, { toolUseId: null }),
    ]);
    expect(out).toHaveLength(3);
    expect(out[2].id).toBe('e5');
  });

  it('交互确认卡片行不参与配对（保持可操作）', () => {
    const card = row(1, { interaction: { status: 'pending' }, toolUseId: 'call-1' });
    const out = pairToolEvents([card, toolView(2, 'PostToolUse', 'call-1')]);
    expect(out).toHaveLength(2);
    expect(out[0].interaction).toBeTruthy();
  });

  it('Post 的决策传播到配对行（deny 徽标依据）', () => {
    const out = pairToolEvents([
      toolView(1, 'PreToolUse', 'c1'),
      toolView(2, 'PostToolUse', 'c1', {
        decision: { verdict: 'deny', reason: 'blocked' },
      }),
    ]);
    expect(out[0].decision?.verdict).toBe('deny');
  });
});

describe('applyFilters 配对行关键词检索（FR-1.6）', () => {
  it('关键词可命中 Post 的 tool_response 内容', () => {
    const pre = toolView(1, 'PreToolUse', 'k1', { summary: 'PreToolUse bash' });
    const post = toolView(2, 'PostToolUse', 'k1', {
      raw: { tool_response: { stdout: 'panicked at src/main.rs:42' } },
    });
    const paired = pairToolEvents([pre, post]);
    expect(paired).toHaveLength(1);
    const hit = applyFilters(paired, { keyword: 'panicked' });
    expect(hit).toHaveLength(1);
    expect(hit[0].id).toBe('e1');
    const miss = applyFilters(paired, { keyword: '不存在的词' });
    expect(miss).toHaveLength(0);
  });
});
