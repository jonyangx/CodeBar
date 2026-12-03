import { describe, it, expect } from 'vitest';
// BRD-002 FR-3.5 Markdown 双条件检测（字段名白名单 + 格式特征）
import { looksLikeMarkdown, isMarkdownFieldValue } from './markdown.js';

describe('looksLikeMarkdown（格式特征条件）', () => {
  it('标题行 → true', () => {
    expect(looksLikeMarkdown('# Title\n\nsome text')).toBe(true);
    expect(looksLikeMarkdown('## Sub\n\ncontent')).toBe(true);
  });

  it('围栏代码块 → true', () => {
    expect(looksLikeMarkdown('```js\nconst a = 1;\n```')).toBe(true);
  });

  it('两个以上弱特征（列表+表格）→ true', () => {
    expect(looksLikeMarkdown('- item\n\n| a | b |\n| - | - |')).toBe(true);
  });

  it('单个弱特征（仅列表）→ false（保守防误判）', () => {
    expect(looksLikeMarkdown('- a\n- b')).toBe(false);
  });

  it('纯文本 → false', () => {
    expect(looksLikeMarkdown('hello world\nsecond line')).toBe(false);
  });

  it('含 # 注释的 shell 输出 → false（AC-10 反例）', () => {
    expect(looksLikeMarkdown('#!/bin/bash\n# comment\necho hi')).toBe(false);
    expect(looksLikeMarkdown('# build steps\nnpm run build\ncargo build')).toBe(false);
  });
});

describe('isMarkdownFieldValue（白名单 + 特征 双条件）', () => {
  it('白名单字段 content + Markdown 特征 → true', () => {
    expect(isMarkdownFieldValue('content', '# Heading\n\nbody text here')).toBe(true);
  });

  it('白名单字段 text + Markdown 特征 → true', () => {
    expect(isMarkdownFieldValue('text', '```bash\necho hi\n```')).toBe(true);
  });

  it('白名单字段 originalFile + Markdown 特征 → true', () => {
    expect(isMarkdownFieldValue('originalFile', '## Section\n- a\n- b\n| t |')).toBe(true);
  });

  it('非白名单字段（stdout）即使含 # → false（AC-10）', () => {
    expect(isMarkdownFieldValue('stdout', '#!/bin/bash\n# install notes\necho hi')).toBe(false);
    expect(isMarkdownFieldValue('stderr', '# heading-like\nlist:\n- a')).toBe(false);
  });

  it('白名单字段但无 Markdown 特征 → false', () => {
    expect(isMarkdownFieldValue('content', 'plain text without features')).toBe(false);
  });

  it('非字符串 / 空 / 过短 → false', () => {
    expect(isMarkdownFieldValue('content', 42)).toBe(false);
    expect(isMarkdownFieldValue('content', null)).toBe(false);
    expect(isMarkdownFieldValue('content', '# x')).toBe(false);
  });

  it('字段名大小写不敏感', () => {
    expect(isMarkdownFieldValue('Content', '# Heading\n\nbody')).toBe(true);
  });
});
