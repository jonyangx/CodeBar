// Codebar FR-3 载荷预算 / FR-3.4 content 数组识别 / D8 jq 命令生成（BRD-002）。

export const DEFAULT_BYTE_THRESHOLD = 2048;
export const DEFAULT_LINE_THRESHOLD = 50;

function payloadString(value) {
  return typeof value === 'string' ? value : JSON.stringify(value, null, 2);
}

/**
 * FR-3.1/3.2: 载荷长度预算。超过阈值（默认 2KB 或 50 行）→ oversized，默认折叠。
 * @returns {{bytes: number, lines: number, firstLine: string, text: string, oversized: boolean}}
 */
export function budgetInfo(value, { byteThreshold = DEFAULT_BYTE_THRESHOLD, lineThreshold = DEFAULT_LINE_THRESHOLD } = {}) {
  const text = payloadString(value ?? '');
  const bytes = new TextEncoder().encode(text).length;
  const rawLines = text.split('\n');
  const lines = text.endsWith('\n') ? rawLines.length - 1 : rawLines.length;
  const firstLine = (rawLines[0] || '').slice(0, 200);
  const oversized = bytes > byteThreshold || lines > lineThreshold;
  return { bytes, lines, firstLine, text, oversized };
}

/**
 * D8: 生成可直接粘贴终端的等价 jq 命令。
 * JSON 中的单引号按 POSIX '\'' 方式转义。
 */
export function buildJqCommand(value, path = '.tool_response') {
  const json = typeof value === 'string' ? value : JSON.stringify(value);
  const escaped = json.replace(/'/g, `'\\''`);
  return `echo '${escaped}' | jq '${path}'`;
}

/**
 * FR-3.4: 识别 Claude 消息 content 数组 [{type:'text'|'image',...}]。
 */
export function isContentArray(value) {
  if (!Array.isArray(value) || value.length === 0) return false;
  return value.every(
    (item) =>
      item &&
      typeof item === 'object' &&
      (item.type === 'text'
        ? typeof item.text === 'string'
        : item.type === 'image'),
  );
}
