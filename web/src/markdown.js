// Codebar FR-3.5 Markdown 格式感知渲染（BRD-002）。
// 检测双条件: 字段名白名单 + Markdown 格式特征；渲染必须经 DOMPurify 净化。
// 纯检测逻辑与 DOM 渲染分离，检测可单测。

const MD_FIELD_WHITELIST = new Set(['content', 'text', 'originalfile', 'markdown']);
const MIN_LENGTH = 10;

function hasStrongFeature(text) {
  // 围栏代码块成对出现
  if ((text.match(/```/g) || []).length >= 2) return true;
  const headings = text.match(/^#{1,6}\s+.+$/gm) || [];
  if (headings.length >= 2) return true;
  if (headings.length === 1) {
    // 单标题需后接空行才视为 Markdown 结构；紧跟内容的 # 更像 shell/配置注释
    return /^#{1,6}\s+.+\n\s*\n/m.test(text);
  }
  return false;
}

function countWeakFeatures(text) {
  let count = 0;
  if (/^[*+-]\s+\S/m.test(text)) count++;
  if (/^\d+\.\s+\S/m.test(text)) count++;
  if (/^\|.+\|\s*$/m.test(text)) count++;
  if (/^>\s+\S/m.test(text)) count++;
  if (/\[[^\]]+\]\([^)]+\)/.test(text)) count++;
  if (/^---+\s*$/m.test(text)) count++;
  return count;
}

/** 格式特征条件: 强特征（围栏对/多标题/标题+空行），或 ≥2 个弱特征。 */
export function looksLikeMarkdown(text) {
  if (typeof text !== 'string' || text.length < MIN_LENGTH) return false;
  // shebang 直接判为脚本输出，永非 Markdown（AC-10）
  if (/^#!/m.test(text)) return false;
  if (hasStrongFeature(text)) return true;
  return countWeakFeatures(text) >= 2;
}

/**
 * 双条件检测（D9）。
 * @param {string} field 字段名
 * @param {*} value 字段值
 */
export function isMarkdownFieldValue(field, value) {
  if (typeof value !== 'string' || value.length < MIN_LENGTH) return false;
  if (!MD_FIELD_WHITELIST.has(String(field || '').toLowerCase())) return false;
  return looksLikeMarkdown(value);
}
