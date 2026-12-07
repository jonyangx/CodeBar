/**
 * Pi Coding Agent -> Codebar Extension Bridge
 *
 * 将本文件复制到 ~/.pi/agent/extensions/codebar.ts 或 .pi/extensions/codebar.ts，
 * 即可自动将 Pi Agent 生命周期事件推送到 Codebar (http://10.65.168.100:17527/hook/pi)。
 *
 * 可选环境变量:
 *   CODEBAR_PI_HOOK_URL      默认 http://10.65.168.100:17527/hook/pi
 *   CODEBAR_HOOK_TOKEN       可选的 Bearer 令牌，接入 Android 时使用应用显示的令牌
 *   CODEBAR_BLOCK_DANGEROUS  设为 "1" 时对危险 bash 命令（如 rm -rf / git push -f）挂起等待浏览器审批
 */

const HOOK_URL = process.env.CODEBAR_PI_HOOK_URL || "http://10.65.168.100:17527/hook/pi";
const HOOK_TOKEN = process.env.CODEBAR_HOOK_TOKEN;
const BLOCK_DANGEROUS = process.env.CODEBAR_BLOCK_DANGEROUS === "1";

const PASSIVE_EVENTS = [
  "session_start",
  "session_shutdown",
  "input",
  "before_agent_start",
  "agent_start",
  "agent_end",
  "turn_start",
  "turn_end",
  "tool_result",
  "session_before_compact",
  "session_compact",
  "user_bash",
  "model_select",
] as const;

/** 服务端 HookOutput（camelCase）中扩展用到的判定字段 */
interface CodebarHookResponse {
  continue?: boolean;
  decision?: string;
  reason?: string;
  hookSpecificOutput?: {
    decision?: { behavior?: string; message?: string };
  };
}

function resolveSessionId(ctx: any): string {
  return (
    ctx?.sessionManager?.getSessionId?.() ||
    ctx?.sessionId ||
    `pi-${process.pid}`
  );
}

async function postToCodebar(
  eventName: string,
  event: Record<string, unknown>,
  ctx: any,
  timeoutMs: number,
  extra: Record<string, unknown> = {}
): Promise<CodebarHookResponse | null> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const payload = {
      ...sanitizeEvent(event),
      session_id: resolveSessionId(ctx),
      hook_event_name: eventName,
      client: "pi-agent",
      cwd: ctx?.cwd || process.cwd(),
      ...extra,
    };
    const resp = await fetch(HOOK_URL, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        "X-Codebar-Client": "pi-agent",
        ...(HOOK_TOKEN ? { Authorization: `Bearer ${HOOK_TOKEN}` } : {}),
      },
      body: JSON.stringify(payload),
      signal: controller.signal,
    });
    if (!resp.ok) return null;
    return (await resp.json()) as CodebarHookResponse;
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

/**
 * 服务端 HookInput 把 type / event / hook_event 定义为 hook_event_name 的 serde alias：
 * pi 原生事件自带 "type" 字段，若原样透传会与追加的 hook_event_name 撞成
 * duplicate field，服务端直接 422 拒收（JS 层覆盖键解决不了 serde alias 碰撞）。
 * 另外 message / error 在 pi 事件里可能是对象，服务端字段是 Option<String>。
 */
function sanitizeEvent(event: Record<string, unknown> | undefined | null): Record<string, unknown> {
  if (!event) return {};
  const clean: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(event)) {
    if (key === "type" || key === "event" || key === "hook_event") continue;
    if ((key === "message" || key === "error") && value !== null && typeof value === "object") {
      try {
        clean[key] = JSON.stringify(value).slice(0, 2000);
      } catch {
        continue; // 循环引用等极端情况直接丢弃该字段
      }
      continue;
    }
    clean[key] = value;
  }
  return clean;
}

export default function codebarExtension(pi: any) {
  for (const eventName of PASSIVE_EVENTS) {
    pi.on(eventName, async (event: any, ctx: any) => {
      await postToCodebar(eventName, event, ctx, 5000);
    });
  }

  pi.on("tool_call", async (event: any, ctx: any) => {
    const toolName = event?.toolName || event?.tool_name || "";
    const command = String(event?.input?.command || "");
    const needsApproval =
      toolName === "ask_user" ||
      toolName === "AskUserQuestion" ||
      (BLOCK_DANGEROUS &&
        toolName.toLowerCase() === "bash" &&
        /(rm\s+-rf|git\s+push\s+--?f|mkfs|dd\s+if=)/i.test(command));

    const resp = await postToCodebar(
      "tool_call",
      event,
      ctx,
      needsApproval ? 310_000 : 5000,
      needsApproval ? { blocking: true } : {}
    );

    if (needsApproval && resp) {
      const denied =
        resp.continue === false ||
        resp.decision === "deny" ||
        resp.decision === "block" ||
        resp.hookSpecificOutput?.decision?.behavior === "deny";
      if (denied) {
        return {
          block: true,
          reason:
            resp.reason ||
            resp.hookSpecificOutput?.decision?.message ||
            "Blocked by user in Codebar Web UI",
        };
      }
    }
  });
}
