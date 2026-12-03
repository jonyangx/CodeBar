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
