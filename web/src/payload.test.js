import { describe, it, expect } from 'vitest';
// BRD-002 FR-3 载荷预算 / FR-3.4 content 数组 / D8 jq 命令
import { budgetInfo, buildJqCommand, isContentArray } from './payload.js';

describe('budgetInfo (FR-3.1 / FR-3.2)', () => {
  it('小载荷不超阈值', () => {
    const b = budgetInfo('hello world');
    expect(b.oversized).toBe(false);
    expect(b.firstLine).toBe('hello world');
  });

  it('超过 2KB 字节阈值 → oversized（AC-3）', () => {
    const big = 'x'.repeat(2049);
    const b = budgetInfo(big);
    expect(b.oversized).toBe(true);
    expect(b.bytes).toBeGreaterThanOrEqual(2048);
  });

  it('超过 50 行阈值 → oversized', () => {
    const b = budgetInfo(Array.from({ length: 51 }, (_, i) => `line ${i}`).join('\n'));
    expect(b.oversized).toBe(true);
    expect(b.lines).toBe(51);
  });

  it('恰好 2KB / 50 行不折叠（边界）', () => {
    expect(budgetInfo('x'.repeat(2048)).oversized).toBe(false);
    expect(budgetInfo(Array.from({ length: 50 }, (_, i) => i).join('\n')).oversized).toBe(false);
  });

  it('首行预览正确（FR-3.1）', () => {
    expect(budgetInfo('first\nsecond\nthird').firstLine).toBe('first');
  });

  it('对象载荷序列化后计量', () => {
    const b = budgetInfo({ stdout: 'x'.repeat(3000) });
    expect(b.oversized).toBe(true);
  });
});

describe('buildJqCommand (D8 / FR-3.3)', () => {
  it('生成可执行 echo | jq 形态', () => {
    const cmd = buildJqCommand({ a: 1 }, '.tool_response');
    expect(cmd).toBe(`echo '{"a":1}' | jq '.tool_response'`);
  });

  it("JSON 含单引号时正确转义（POSIX quote）", () => {
    const cmd = buildJqCommand({ msg: "it's here" }, '.tool_response.stdout');
    expect(cmd).toContain(`'\\''`);
    expect(cmd).toMatch(/^echo '.+' \| jq '\.tool_response\.stdout'$/);
  });

  it('默认根路径 .tool_response', () => {
    const cmd = buildJqCommand({});
    expect(cmd.endsWith("| jq '.tool_response'")).toBe(true);
  });
});

describe('isContentArray (FR-3.4 / AC-4)', () => {
  it('text+image content 数组 → true', () => {
    expect(
      isContentArray([
        { type: 'text', text: 'hello' },
        { type: 'image', source: { type: 'base64' } },
      ]),
    ).toBe(true);
  });

  it('纯 text 数组 → true', () => {
    expect(isContentArray([{ type: 'text', text: 'a' }])).toBe(true);
  });

  it('非 content 形状的对象数组 → false', () => {
    expect(isContentArray([{ foo: 1 }, { bar: 2 }])).toBe(false);
  });

  it('字符串 / 普通对象 → false', () => {
    expect(isContentArray('plain')).toBe(false);
    expect(isContentArray({ type: 'text' })).toBe(false);
    expect(isContentArray(null)).toBe(false);
  });
});

describe('budgetInfo P0 防线: 序列化失败不抛错', () => {
  it('循环引用对象返回占位文本而非抛 RangeError/TypeError', () => {
    const a = {};
    a.self = a;
    expect(() => budgetInfo(a)).not.toThrow();
    expect(budgetInfo(a).text).toBe('[对象过大或无法序列化]');
  });
});
