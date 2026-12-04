// Codebar 交互确认卡片（AskUserQuestion / PermissionRequest / Elicitation）。
// 自 static/index.html buildInteractionCard 原样移植（BRD-002 非目标: 不改造确认卡片，
// 仅沿用现有视觉规范）。交互行为（respond API、选项校验）保持不变。

import { escapeHtml, formatTime, formatDuration } from './util.js';

export function buildInteractionCard(ev, { serverNow }) {
  const card = ev.interaction;
  const isPending = card.status === 'pending';
  const isAsk = card.kind === 'ask';

  const el = document.createElement('div');
  el.className = `confirm-card ${card.status}`;

  // P0: 畸形/缺失 expires_at 收敛为数字（NaN 倒计时 + 属性注入双防）
  const expiresAt = Number(card.expires_at) || 0;
  const remainSecs = expiresAt > 0 ? Math.max(0, Math.ceil((expiresAt - serverNow()) / 1000)) : 0;
  const titleText = isAsk
    ? (ev.tool_name === 'AskUserQuestion' ? 'AskUserQuestion · 需要用户回答' : `${ev.hook_event_name} · 需要用户确认`)
    : `PermissionRequest · 权限审批 (${card.permission ? card.permission.tool_name : (ev.tool_name || 'Tool')})`;

  let statusBadge = '';
  if (isPending) {
    statusBadge = `<span class="card-countdown" data-timer-card="${escapeHtml(card.id)}" data-expires-at="${expiresAt}">等待确认 · 剩余 ${formatDuration(remainSecs)}</span>`;
  } else if (card.status === 'resolved') {
    statusBadge = `<span class="badge" style="background:var(--emerald-soft);color:#6ee7b7;">已确认</span>`;
  } else if (card.status === 'timeout') {
    statusBadge = `<span class="badge" style="background:var(--rose-soft);color:#fda4af;">已超时</span>`;
  } else {
    statusBadge = `<span class="badge badge-dim">已取消</span>`;
  }

  const headerHtml = `
    <div class="card-header">
      <div class="card-title">
        <span class="dot ${isPending ? 'warn' : (card.status === 'resolved' ? 'ok' : 'dim')}"></span>
        <span>${escapeHtml(titleText)}</span>
      </div>
      <div style="display:flex;align-items:center;gap:10px;">
        ${statusBadge}
        <span class="bubble-time">${formatTime(ev.timestamp)}</span>
      </div>
    </div>
  `;

  let bodyHtml = '';
  if (isAsk) {
    // P0: questions/options 必须是数组 —— 畸形形状曾把整条时间线渲染炸掉
    const qs = Array.isArray(card.questions) ? card.questions : [];
    if (qs.length === 0) {
      bodyHtml = `
        <div class="question-block">
          <div class="q-text">${escapeHtml(ev.summary)}</div>
          ${isPending ? `<input type="text" class="text-input" data-custom-input="0" aria-label="回复内容" placeholder="请输入回复内容…" />` : ''}
        </div>
      `;
    } else {
      bodyHtml = qs.map((q, qi) => {
        const inputType = q.multi_select ? 'checkbox' : 'radio';
        const inputName = `q_${card.id}_${qi}`;
        const options = Array.isArray(q.options) ? q.options : [];
        const optionsHtml = options.map((opt) => {
          const o = opt && typeof opt === 'object' ? opt : { label: opt == null ? '' : String(opt) };
          return `
          <label class="option-item">
            <input type="${inputType}" name="${escapeHtml(inputName)}" value="${escapeHtml(o.label)}" ${!isPending ? 'disabled' : ''} data-q-index="${qi}" />
            <div>
              <div class="option-label">${escapeHtml(o.label)}</div>
              ${o.description ? `<div class="option-desc">${escapeHtml(o.description)}</div>` : ''}
            </div>
          </label>
        `;
        }).join('');

        return `
          <div class="question-block">
            <div class="q-head">
              ${q.header ? `<span class="ev-tag warn">${escapeHtml(q.header)}</span>` : ''}
              <span class="ev-tag">${q.multi_select ? '多选' : '单选'}</span>
              <span class="q-text">${escapeHtml(q.question)}</span>
            </div>
            ${optionsHtml ? `<div class="options-grid">${optionsHtml}</div>` : ''}
            ${isPending ? `<input type="text" class="text-input" data-custom-input="${qi}" aria-label="自定义回答（第 ${qi + 1} 题）" placeholder="自定义回答（可选，填写后会附加或作为答案提交）" />` : ''}
          </div>
        `;
      }).join('');
    }
  } else {
    const p = card.permission || { tool_name: ev.tool_name || 'Tool', action: ev.summary, details: null };
    bodyHtml = `
      <div class="perm-box">
        <div class="perm-action">
          <span class="ev-tag tool" style="margin-right:8px;">${escapeHtml(p.tool_name)}</span>
          <span>${escapeHtml(p.action)}</span>
        </div>
        ${p.details ? `<div class="perm-code">${escapeHtml(p.details)}</div>` : ''}
      </div>
      ${isPending ? `<input type="text" class="text-input" data-perm-reason aria-label="备注或拒绝原因（可选）" placeholder="备注或拒绝原因（可选）" />` : ''}
    `;
  }

  let resultHtml = '';
  if (!isPending) {
    const boxCls = card.status === 'resolved' ? 'resolved-box' : 'resolved-box ended';
    const costMs = card.resolved_at ? Math.max(0, card.resolved_at - card.created_at) : 0;
    resultHtml = `
      <div class="${boxCls}">
        <span>${escapeHtml(card.response_summary || '已处理')}</span>
        <span class="bubble-time">${card.resolved_at ? `耗时 ${(costMs / 1000).toFixed(1)}s` : ''}</span>
      </div>
    `;
  }

  const rawJsonHtml = `
    <details class="raw-json">
      <summary>查看原始 Hook JSON</summary>
      <pre>${escapeHtml(JSON.stringify(ev.raw || {}, null, 2))}</pre>
    </details>
  `;

  let footerHtml = '';
  if (isPending) {
    if (isAsk) {
      footerHtml = `
        <div class="card-footer">
          <button class="btn btn-deny" data-action="decline">拒绝 / 取消</button>
          <button class="btn btn-primary" data-action="submit-ask">确认提交并继续</button>
        </div>
      `;
    } else {
      footerHtml = `
        <div class="card-footer">
          <button class="btn btn-deny" data-action="deny">拒绝 (Deny)</button>
          <button class="btn btn-allow" data-action="allow">允许执行 (Allow)</button>
        </div>
      `;
    }
  }

  el.innerHTML = `${headerHtml}<div class="card-body">${bodyHtml}${resultHtml}${rawJsonHtml}</div>${footerHtml}`;

  if (isPending) {
    el.querySelectorAll('.option-item input').forEach((inp) => {
      inp.addEventListener('change', () => {
        const qi = inp.getAttribute('data-q-index');
        el.querySelectorAll(`.option-item input[data-q-index="${qi}"]`).forEach((sibling) => {
          sibling.closest('.option-item').classList.toggle('selected', sibling.checked);
        });
      });
    });

    const disableButtons = (disabled) => {
      el.querySelectorAll('.card-footer button').forEach((b) => { b.disabled = disabled; });
    };

    const submitResponse = async (payload) => {
      disableButtons(true);
      try {
        const res = await fetch(`/api/pending/${encodeURIComponent(card.id)}/respond`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(payload),
        });
        if (!res.ok) {
          const err = await res.json().catch(() => ({}));
          alert(err.error || '提交失败，可能已超时或已被处理');
          disableButtons(false);
        }
      } catch (err) {
        alert('网络请求失败: ' + err.message);
        disableButtons(false);
      }
    };

    if (isAsk) {
      el.querySelector('[data-action="submit-ask"]').addEventListener('click', () => {
        const qs = Array.isArray(card.questions) ? card.questions : [];
        if (qs.length === 0) {
          const txt = (el.querySelector('[data-custom-input="0"]')?.value || '').trim();
          submitResponse({ decision: 'allow', answer: txt || '确认', answers: [[txt || '确认']] });
          return;
        }
        const answers = qs.map((q, qi) => {
          const checked = Array.from(el.querySelectorAll(`input[data-q-index="${qi}"]:checked`))
            .map((i) => i.value);
          const custom = (el.querySelector(`[data-custom-input="${qi}"]`)?.value || '').trim();
          if (custom) {
            if (q.multi_select) {
              checked.push(custom);
            } else {
              return [custom];
            }
          }
          return checked;
        });

        const missingIdx = answers.findIndex((a, idx) =>
          a.length === 0 && (Array.isArray(qs[idx].options) ? qs[idx].options : []).length > 0);
        if (missingIdx !== -1) {
          alert(`请先为第 ${missingIdx + 1} 个问题选择选项或输入自定义回答`);
          return;
        }

        submitResponse({ decision: 'allow', answers });
      });

      el.querySelector('[data-action="decline"]').addEventListener('click', () => {
        submitResponse({ decision: 'deny', reason: '用户在 Web 控制台取消了操作' });
      });
    } else {
      el.querySelector('[data-action="allow"]').addEventListener('click', () => {
        const reason = (el.querySelector('[data-perm-reason]')?.value || '').trim() || null;
        submitResponse({ decision: 'allow', reason });
      });
      el.querySelector('[data-action="deny"]').addEventListener('click', () => {
        const reason = (el.querySelector('[data-perm-reason]')?.value || '').trim() || null;
        submitResponse({ decision: 'deny', reason });
      });
    }
  }

  return el;
}
