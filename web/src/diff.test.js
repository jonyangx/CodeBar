import { describe, it, expect } from 'vitest';
// BRD-002 FR-2.2 Edit/Write 行级 diff
import { computeLineDiff } from './diff.js';

describe('computeLineDiff (AC-2)', () => {
  it('完全相同 → 全部 ctx', () => {
    const { lines, truncated } = computeLineDiff('a\nb\nc', 'a\nb\nc');
    expect(truncated).toBe(false);
    expect(lines.every((l) => l.type === 'ctx')).toBe(true);
    expect(lines).toHaveLength(3);
  });

  it('新增行 → add', () => {
    const { lines } = computeLineDiff('a\nb', 'a\nb\nc');
    expect(lines.filter((l) => l.type === 'add').map((l) => l.text)).toEqual(['c']);
  });

  it('删除行 → del', () => {
    const { lines } = computeLineDiff('a\nb\nc', 'a\nc');
    expect(lines.filter((l) => l.type === 'del').map((l) => l.text)).toEqual(['b']);
  });

  it('中间修改 → del+add 对，上下文保留', () => {
    const { lines } = computeLineDiff('a\nold\nz', 'a\nnew\nz');
    expect(lines).toEqual([
      { type: 'ctx', text: 'a' },
      { type: 'del', text: 'old' },
      { type: 'add', text: 'new' },
      { type: 'ctx', text: 'z' },
    ]);
  });

  it('old_string/new_string 典型 Edit 场景', () => {
    const { lines } = computeLineDiff('function a() {\n  return 1\n}', 'function a() {\n  return 2\n}');
    const dels = lines.filter((l) => l.type === 'del').length;
    const adds = lines.filter((l) => l.type === 'add').length;
    expect(dels).toBe(1);
    expect(adds).toBe(1);
    expect(lines[0]).toEqual({ type: 'ctx', text: 'function a() {' });
  });

  it('空串 → 全 add / 全 del', () => {
    expect(computeLineDiff('', 'new').lines.every((l) => l.type === 'add')).toBe(true);
    expect(computeLineDiff('old', '').lines.every((l) => l.type === 'del')).toBe(true);
  });

  it('超限输入标记 truncated 不做全量 LCS（性能护栏 NFR-2）', () => {
    // 大面积无公共前后缀的差异块 → 走降级路径
    const a = Array.from({ length: 1600 }, (_, i) => `old-${i}`).join('\n');
    const b = Array.from({ length: 1600 }, (_, i) => `new-${i}`).join('\n');
    expect(computeLineDiff(a, b).truncated).toBe(true);
  });

  it('大文件但差异极小 → 前后缀裁剪后仍精确 diff（不 truncated）', () => {
    const big = Array.from({ length: 6000 }, (_, i) => `line${i}`).join('\n');
    const r1 = computeLineDiff(big, big + '\nextra');
    expect(r1.truncated).toBe(false);
    expect(r1.lines.filter((l) => l.type === 'add').map((l) => l.text)).toEqual(['extra']);
  });
});
