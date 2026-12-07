import { describe, it, expect } from 'vitest';
// BRD-002 FR-4 统一渲染管线: ① 决策/状态提取 + tool 识别
import { extractDecision, extractError, parseToolKey, extractEventView } from './pipeline.js';

describe('extractDecision (FR-2.1 / FR-4①)', () => {
  it('识别 decision: deny + reason', () => {
    expect(extractDecision({ decision: 'deny', reason: 'Destructive command' })).toEqual({
      verdict: 'deny',
      reason: 'Destructive command',
    });
  });

  it('识别 snake_case permission_decision', () => {
    expect(extractDecision({ permission_decision: 'allow' })?.verdict).toBe('allow');
  });

  it('识别 camelCase permissionDecision', () => {
    expect(extractDecision({ permissionDecision: 'ask' })?.verdict).toBe('ask');
  });

  it('识别嵌套 hookSpecificOutput.permissionDecision + Reason', () => {
    const d = extractDecision({
      hookSpecificOutput: { permissionDecision: 'deny', permissionDecisionReason: 'no' },
    });
    expect(d).toEqual({ verdict: 'deny', reason: 'no' });
  });

  it('block/blocked/rejected 归一化为 deny', () => {
    expect(extractDecision({ decision: 'blocked' })?.verdict).toBe('deny');
    expect(extractDecision({ decision: 'rejected' })?.verdict).toBe('deny');
  });

  it('approved/approval 归一化为 allow', () => {
    expect(extractDecision({ decision: 'approved' })?.verdict).toBe('allow');
  });

  it('无决策字段 → null', () => {
    expect(extractDecision({ tool_input: { command: 'ls' } })).toBeNull();
  });

  it('非决策语义的 reason 不产生 verdict', () => {
    expect(extractDecision({ reason: 'just a note' })).toBeNull();
  });
});

describe('extractError (FR-4.4)', () => {
  it('error 字符串 → 返回文本', () => {
    expect(extractError({ error: 'boom' })).toBe('boom');
  });

  it('isError: true → 返回标记文本', () => {
    expect(extractError({ isError: true })).toBeTruthy();
  });

  it('is_error: true → 返回标记文本', () => {
    expect(extractError({ is_error: true })).toBeTruthy();
  });

  it('无错误 → null', () => {
    expect(extractError({ tool_response: { stdout: 'ok' } })).toBeNull();
  });
});

describe('parseToolKey (FR-2.2 路由)', () => {
  it('Bash → bash', () => {
    expect(parseToolKey('Bash').key).toBe('bash');
  });

  it('Edit/Write/MultiEdit/NotebookEdit → edit', () => {
    for (const t of ['Edit', 'Write', 'MultiEdit', 'NotebookEdit']) {
      expect(parseToolKey(t).key).toBe('edit');
    }
  });

  it('Read → read; Grep/Glob → grep', () => {
    expect(parseToolKey('Read').key).toBe('read');
    expect(parseToolKey('Grep').key).toBe('grep');
    expect(parseToolKey('Glob').key).toBe('grep');
  });

  it('WebFetch/WebSearch → web', () => {
    expect(parseToolKey('WebFetch').key).toBe('web');
    expect(parseToolKey('WebSearch').key).toBe('web');
  });

  it('Task/Agent → task', () => {
    expect(parseToolKey('Task').key).toBe('task');
    expect(parseToolKey('Agent').key).toBe('task');
  });

  it('mcp__server__method → mcp + 拆解（FR-2.2）', () => {
    const r = parseToolKey('mcp__github__list_issues');
    expect(r.key).toBe('mcp');
    expect(r.mcp).toEqual({ server: 'github', method: 'list_issues' });
  });

  it('未知 tool → null key', () => {
    const r = parseToolKey('SomeCustomTool');
    expect(r.key).toBeNull();
    expect(r.mcp).toBeNull();
  });

  it('null/空 → null', () => {
    expect(parseToolKey(null).key).toBeNull();
    expect(parseToolKey('').key).toBeNull();
  });
});

describe('extractEventView (FR-4 管线①)', () => {
  it('tool 事件: kind/toolKey/decision/error 全量提取', () => {
    const view = extractEventView({
      id: 'e1',
      hook_event_name: 'PreToolUse',
      tool_name: 'Bash',
      summary: 'rm -rf /tmp/build',
      timestamp: 1700000000000,
      raw: { decision: 'deny', reason: 'blocked' },
    });
    expect(view.kind).toBe('tool');
    expect(view.toolKey).toBe('bash');
    expect(view.decision.verdict).toBe('deny');
    expect(view.isError).toBe(false);
  });

  it('UserPromptSubmit → prompt 类型', () => {
    expect(extractEventView({ hook_event_name: 'UserPromptSubmit', raw: {} }).kind).toBe('prompt');
    expect(extractEventView({ hook_event_name: 'input', raw: {} }).kind).toBe('prompt');
  });

  it('生命周期事件 → lifecycle 类型', () => {
    for (const name of ['SessionStart', 'SessionEnd', 'Stop', 'PreCompact', 'turn_end']) {
      expect(extractEventView({ hook_event_name: name, raw: {} }).kind).toBe('lifecycle');
    }
  });

  it('Notification → notification 类型', () => {
    expect(extractEventView({ hook_event_name: 'Notification', raw: {} }).kind).toBe('notification');
  });

  it('PermissionRequest → permission 类型', () => {
    expect(extractEventView({ hook_event_name: 'PermissionRequest', raw: {} }).kind).toBe('permission');
  });

  it('PostToolUseFailure → isError 置真（FR-4.4）', () => {
    const view = extractEventView({
      hook_event_name: 'PostToolUseFailure',
      tool_name: 'Bash',
      raw: { error: 'exit 1' },
    });
    expect(view.isError).toBe(true);
    expect(view.errorText).toBe('exit 1');
  });

  it('transcript_path 从 extra 透传（FR-2.4 / D4）', () => {
    const view = extractEventView({
      hook_event_name: 'PreToolUse',
      raw: { transcript_path: '/tmp/t.jsonl' },
    });
    expect(view.transcriptPath).toBe('/tmp/t.jsonl');
  });

  it('未知事件不抛错且 kind=other（NFR-5）', () => {
    const view = extractEventView({ hook_event_name: 'BrandNewEvent', raw: { whatever: 1 } });
    expect(view.kind).toBe('other');
  });

  // ---- 优先级 1/2/3 新字段 ----
  it('toolUseId 优先取服务端提升字段，raw.tool_use_id / raw.toolCallId 依次回退', () => {
    const hoisted = extractEventView({
      hook_event_name: 'PreToolUse',
      tool_use_id: 'toolu_hoisted',
      raw: { tool_use_id: 'toolu_raw' },
    });
    expect(hoisted.toolUseId).toBe('toolu_hoisted');

    const fromRaw = extractEventView({
      hook_event_name: 'PostToolUse',
      raw: { tool_use_id: 'toolu_raw' },
    });
    expect(fromRaw.toolUseId).toBe('toolu_raw');

    const pi = extractEventView({
      hook_event_name: 'tool_result',
      raw: { toolCallId: 'pi-call-1' },
    });
    expect(pi.toolUseId).toBe('pi-call-1');

    const none = extractEventView({ hook_event_name: 'PermissionRequest', raw: {} });
    expect(none.toolUseId).toBeNull();
  });

  it('assistantMessage 取提升字段或 raw.last_assistant_message 回退', () => {
    const stop = extractEventView({
      hook_event_name: 'Stop',
      kind: 'lifecycle',
      assistant_message: '全部完成。',
      raw: {},
    });
    expect(stop.assistantMessage).toBe('全部完成。');

    const fromRaw = extractEventView({
      hook_event_name: 'Stop',
      raw: { last_assistant_message: '来自 raw 的结论' },
    });
    expect(fromRaw.assistantMessage).toBe('来自 raw 的结论');

    const none = extractEventView({ hook_event_name: 'Stop', raw: {} });
    expect(none.assistantMessage).toBeNull();
  });

  it('AssistantNarrative 合成事件 kind=assistant', () => {
    const view = extractEventView({
      hook_event_name: 'AssistantNarrative',
      assistant_message: '我先看一下入口文件。',
    });
    expect(view.kind).toBe('assistant');
    expect(view.assistantMessage).toBe('我先看一下入口文件。');
  });

  it('非字符串 tool_use_id / assistant_message 优雅穿透为 null（NFR-5）', () => {
    const view = extractEventView({
      hook_event_name: 'PreToolUse',
      raw: { tool_use_id: 42, last_assistant_message: { text: 'x' } },
    });
    expect(view.toolUseId).toBeNull();
    expect(view.assistantMessage).toBeNull();
  });
});

describe('extractEventView P0 防线: 畸形事件安全穿透', () => {
  it('null/undefined 事件不抛错，返回空视图', () => {
    expect(() => extractEventView(null)).not.toThrow();
    expect(() => extractEventView(undefined)).not.toThrow();
    const v = extractEventView(null);
    expect(v.kind).toBe('other');
    expect(v.hookEvent).toBe('Event');
    expect(v.raw).toEqual({});
  });

  it('非对象事件（数字/字符串）同样穿透', () => {
    expect(() => extractEventView(42)).not.toThrow();
    expect(() => extractEventView('boom')).not.toThrow();
  });
});

describe('Antigravity (AGY) 事件与工具适配', () => {
  it('AGY 内置工具名称映射到对应渲染器 key', () => {
    expect(parseToolKey('run_command').key).toBe('bash');
    expect(parseToolKey('edit_file').key).toBe('edit');
    expect(parseToolKey('write_file').key).toBe('edit');
    expect(parseToolKey('replace_file_content').key).toBe('edit');
    expect(parseToolKey('read_file').key).toBe('read');
    expect(parseToolKey('view_file').key).toBe('read');
    expect(parseToolKey('grep_search').key).toBe('grep');
    expect(parseToolKey('find_by_name').key).toBe('grep');
    expect(parseToolKey('invoke_subagent').key).toBe('task');
    expect(parseToolKey('search_web').key).toBe('web');
    expect(parseToolKey('call_mcp_tool').key).toBe('mcp');
    const mcp = parseToolKey('mcp_magpie-artifacts_publish_artifact');
    expect(mcp.key).toBe('mcp');
    expect(mcp.mcp).toEqual({ server: 'magpie-artifacts', method: 'publish_artifact' });
  });

  it('PreInvocation / PostInvocation 归类为 lifecycle', () => {
    expect(extractEventView({ hook_event_name: 'PreInvocation', raw: {} }).kind).toBe('lifecycle');
    expect(extractEventView({ hook_event_name: 'PostInvocation', raw: {} }).kind).toBe('lifecycle');
  });

  it('从 AGY raw.toolCall 回退提取 toolName / toolUseId / transcriptPath', () => {
    const view = extractEventView({
      id: 'agy-1',
      hook_event_name: 'PreToolUse',
      raw: {
        conversationId: 'conv-1',
        transcriptPath: '/tmp/.gemini/antigravity-cli/transcript.jsonl',
        toolCall: { id: 'toolu_agy_99', name: 'run_command', args: { CommandLine: 'cargo test' } },
      },
    });
    expect(view.toolName).toBe('run_command');
    expect(view.toolKey).toBe('bash');
    expect(view.toolUseId).toBe('toolu_agy_99');
    expect(view.transcriptPath).toBe('/tmp/.gemini/antigravity-cli/transcript.jsonl');
  });

  it('AGY PostToolUse 非空 error 标记为错误，空字符串不标记错误', () => {
    const ok = extractEventView({ hook_event_name: 'PostToolUse', tool_name: 'run_command', raw: { error: '' } });
    expect(ok.isError).toBe(false);
    const err = extractEventView({ hook_event_name: 'PostToolUse', tool_name: 'run_command', raw: { error: 'exit status 1' } });
    expect(err.isError).toBe(true);
    expect(err.errorText).toBe('exit status 1');
  });
});
