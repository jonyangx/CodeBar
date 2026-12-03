// Codebar FR-2.2 Edit/Write 行级 diff（BRD-002）。
// 前后缀裁剪 + LCS；超限输入走快速降级，避免 O(n²) 冻结页面（NFR-2）。

const MAX_LCS_LINES = 1500;

function splitLines(text) {
  if (text === '') return [];
  return String(text).split('\n');
}

/**
 * @param {string} oldStr
 * @param {string} newStr
 * @returns {{lines: Array<{type:'ctx'|'add'|'del', text: string}>, truncated: boolean}}
 */
export function computeLineDiff(oldStr, newStr) {
  const a = splitLines(oldStr);
  const b = splitLines(newStr);

  // 公共前后缀裁剪
  let pre = 0;
  while (pre < a.length && pre < b.length && a[pre] === b[pre]) pre++;
  let sufA = a.length;
  let sufB = b.length;
  while (sufA > pre && sufB > pre && a[sufA - 1] === b[sufB - 1]) {
    sufA--;
    sufB--;
  }
  const midA = a.slice(pre, sufA);
  const midB = b.slice(pre, sufB);

  const lines = [];
  for (let i = 0; i < pre; i++) lines.push({ type: 'ctx', text: a[i] });

  let truncated = false;
  if (midA.length > MAX_LCS_LINES || midB.length > MAX_LCS_LINES) {
    // 超限: 不做全量 diff，整块替换呈现
    for (const t of midA) lines.push({ type: 'del', text: t });
    for (const t of midB) lines.push({ type: 'add', text: t });
    truncated = midA.length + midB.length > 0;
  } else {
    // LCS DP
    const n = midA.length;
    const m = midB.length;
    const dp = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
    for (let i = n - 1; i >= 0; i--) {
      for (let j = m - 1; j >= 0; j--) {
        dp[i][j] = midA[i] === midB[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
      }
    }
    let i = 0;
    let j = 0;
    while (i < n && j < m) {
      if (midA[i] === midB[j]) {
        lines.push({ type: 'ctx', text: midA[i] });
        i++;
        j++;
      } else if (dp[i + 1][j] >= dp[i][j + 1]) {
        lines.push({ type: 'del', text: midA[i] });
        i++;
      } else {
        lines.push({ type: 'add', text: midB[j] });
        j++;
      }
    }
    while (i < n) lines.push({ type: 'del', text: midA[i++] });
    while (j < m) lines.push({ type: 'add', text: midB[j++] });
  }

  for (let k = sufA; k < a.length; k++) lines.push({ type: 'ctx', text: a[k] });
  return { lines, truncated };
}
