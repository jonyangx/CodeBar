import { describe, it, expect } from 'vitest';
// BRD-002 §5 事件颜色映射 + FR-5.1 决策色优先级
import { eventColor } from './colors.js';

describe('eventColor (docs/brd/002 §5)', () => {
  it('deny 决策优先于工具类别色（FR-5.1: Bash deny → 红）', () => {
    const c = eventColor({ toolKey: 'bash', decision: { verdict: 'deny' }, isError: false });
    expect(c.cls).toBe('c-deny');
  });

  it('block 视同 deny → 红', () => {
    const c = eventColor({ toolKey: 'edit', decision: { verdict: 'deny' }, isError: false });
    expect(c.cls).toBe('c-deny');
  });

  it('isError → 红（跨色标优先级最高）', () => {
    expect(eventColor({ toolKey: 'read', decision: null, isError: true }).cls).toBe('c-deny');
  });

  it('ask 决策 → 黄', () => {
    expect(eventColor({ toolKey: null, decision: { verdict: 'ask' }, isError: false }).cls).toBe('c-ask');
  });

  it('Bash → 橙 c-bash', () => {
    expect(eventColor({ toolKey: 'bash', decision: null, isError: false }).cls).toBe('c-bash');
  });

  it('Edit/Write 族 → 蓝 c-edit', () => {
    expect(eventColor({ toolKey: 'edit', decision: null, isError: false }).cls).toBe('c-edit');
  });

  it('Read/Glob/Grep 查询类 → 灰 c-read', () => {
    expect(eventColor({ toolKey: 'grep', decision: null, isError: false }).cls).toBe('c-read');
    expect(eventColor({ toolKey: 'read', decision: null, isError: false }).cls).toBe('c-read');
  });

  it('Web → 青 c-web', () => {
    expect(eventColor({ toolKey: 'web', decision: null, isError: false }).cls).toBe('c-web');
  });

  it('Task/Agent → 紫 c-task', () => {
    expect(eventColor({ toolKey: 'task', decision: null, isError: false }).cls).toBe('c-task');
  });

  it('生命周期事件 → 淡绿 c-lifecycle', () => {
    expect(eventColor({ toolKey: null, kind: 'lifecycle', decision: null, isError: false }).cls).toBe('c-lifecycle');
  });

  it('Notification/ask 类 → 黄 c-ask', () => {
    expect(eventColor({ toolKey: null, kind: 'notification', decision: null, isError: false }).cls).toBe('c-ask');
  });

  it('用户输入 prompt → 蓝 c-prompt', () => {
    expect(eventColor({ toolKey: null, kind: 'prompt', decision: null, isError: false }).cls).toBe('c-prompt');
  });

  it('未知事件 → 中性灰 c-unknown', () => {
    expect(eventColor({ toolKey: null, kind: 'other', decision: null, isError: false }).cls).toBe('c-unknown');
  });

  it('allow 决策不覆盖工具类别色', () => {
    const c = eventColor({ toolKey: 'bash', decision: { verdict: 'allow' }, isError: false });
    expect(c.cls).toBe('c-bash');
  });
});
