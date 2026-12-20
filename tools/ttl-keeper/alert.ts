// Alert delivery for the TTL keeper.
//
// A commitment that is archived mid-season is an outage for real money, so the
// keeper must be loud when it cannot keep one alive. Two channels, either or
// both:
//
//   GitHub issue   $GITHUB_TOKEN + $GITHUB_REPOSITORY. One open issue labelled
//                  `ttl-alert` is kept per repository: a still-failing run
//                  comments on it instead of opening a new one every day, and
//                  the first healthy run comments and closes it.
//   Webhook        $TTL_ALERT_WEBHOOK, a Slack-compatible `{ "text": ... }` POST.
//
// Delivery failing is itself an error: an alert that did not arrive must not
// look like one that did.

import type { ContractReport, Report } from "./ttl-keeper.ts";

export type AlertReason = "extension_failed" | "not_extended" | "unreadable";

export const ALERT_LABEL = "ttl-alert";
export const ALERT_TITLE = "TTL keeper: commitments at risk of archival";

const REASON_TEXT: Record<AlertReason, string> = {
  extension_failed: "extension failed and expiry is close",
  not_extended: "close to expiry and nothing extended it",
  unreadable: "cannot be read (it may already be archived)",
};

export type FetchLike = (
  url: string,
  init: { method: string; headers: Record<string, string>; body?: string },
) => Promise<{ ok: boolean; status: number; json(): Promise<any>; text(): Promise<string> }>;

export function alerts(report: Report): ContractReport[] {
  return report.contracts.filter((c) => c.alert);
}

function describe(c: ContractReport, report: Report): string {
  const remaining = c.before ? Math.min(c.before.instanceRemaining, c.before.codeRemaining) : undefined;
  const left =
    remaining === undefined
      ? "TTL unknown"
      : remaining === 0
        ? "TTL is 0: expired or archived, so it must be restored before it can be extended"
        : `${remaining} ledgers (~${(remaining / 17_280).toFixed(1)} days) left`;
  const why = c.alert ? REASON_TEXT[c.alert] : "";
  const detail = c.error ? `\n  - error: ${c.error.split("\n")[0]}` : "";
  return `- \`${c.id}\` on ${report.network}: ${why}; ${left}${detail}`;
}

/** The issue/webhook text for a report, or null when nobody needs to act. */
export function alertMessage(report: Report): { title: string; body: string } | null {
  const needing = alerts(report);
  if (needing.length === 0) return null;
  const body = [
    `The TTL keeper ran at ${report.checkedAt} against ${report.rpcUrl} and ${needing.length} ` +
      `commitment${needing.length === 1 ? "" : "s"} need${needing.length === 1 ? "s" : ""} attention ` +
      `(alert window: ${(report.alertWithinLedgers / 17_280).toFixed(0)} days).`,
    "",
    ...needing.map((c) => describe(c, report)),
    "",
    "An archived commitment cannot be used until it is restored, and every function of it fails " +
      "meanwhile. Extend it with `stellar contract extend`, restore it if it has already been " +
      "archived, or fund the keeper's account. See `docs/storage-ttl.md`.",
  ].join("\n");
  return { title: ALERT_TITLE, body };
}

interface Target {
  token: string;
  repository: string;
  api: string;
}

function githubTarget(env: NodeJS.ProcessEnv): Target | undefined {
  if (!env.GITHUB_TOKEN || !env.GITHUB_REPOSITORY) return undefined;
  return {
    token: env.GITHUB_TOKEN,
    repository: env.GITHUB_REPOSITORY,
    api: (env.GITHUB_API_URL || "https://api.github.com").replace(/\/$/, ""),
  };
}

async function github(
  fetchFn: FetchLike,
  target: Target,
  method: string,
  path: string,
  body?: unknown,
): Promise<any> {
  const response = await fetchFn(`${target.api}/repos/${target.repository}${path}`, {
    method,
    headers: {
      Authorization: `Bearer ${target.token}`,
      Accept: "application/vnd.github+json",
      "X-GitHub-Api-Version": "2022-11-28",
      "Content-Type": "application/json",
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!response.ok) {
    // 422 on a label that already exists is expected; the caller decides.
    const detail = (await response.text()).slice(0, 300);
    throw Object.assign(new Error(`GitHub ${method} ${path} failed: ${response.status} ${detail}`), {
      status: response.status,
    });
  }
  return response.status === 204 ? undefined : response.json();
}

async function openAlertIssue(fetchFn: FetchLike, target: Target): Promise<{ number: number } | undefined> {
  const issues = await github(fetchFn, target, "GET", `/issues?state=open&labels=${ALERT_LABEL}&per_page=20`);
  // The issues endpoint also returns pull requests.
  return (issues as Array<{ number: number; pull_request?: unknown }>).find((i) => !i.pull_request);
}

async function ensureLabel(fetchFn: FetchLike, target: Target): Promise<void> {
  try {
    await github(fetchFn, target, "POST", "/labels", {
      name: ALERT_LABEL,
      color: "d93f0b",
      description: "A HarvestLock commitment is at risk of archival",
    });
  } catch (error: any) {
    if (error?.status !== 422) throw error; // 422: it already exists
  }
}

/**
 * Delivers alerts for a report, and returns log lines describing what was
 * done. Throws if a configured channel could not be reached.
 */
export async function deliverAlerts(
  report: Report,
  env: NodeJS.ProcessEnv,
  fetchFn: FetchLike = fetch as unknown as FetchLike,
): Promise<string[]> {
  const message = alertMessage(report);
  const log: string[] = [];
  const failures: string[] = [];
  const target = githubTarget(env);
  const webhook = env.TTL_ALERT_WEBHOOK;

  if (!target && !webhook) {
    if (message) {
      throw new Error(
        `${alerts(report).length} commitment(s) need attention but no alert channel is configured: ` +
          "set GITHUB_TOKEN and GITHUB_REPOSITORY, and/or TTL_ALERT_WEBHOOK",
      );
    }
    return ["no alerts, and no alert channel configured"];
  }

  if (target) {
    try {
      const existing = await openAlertIssue(fetchFn, target);
      if (message && existing) {
        await github(fetchFn, target, "POST", `/issues/${existing.number}/comments`, { body: message.body });
        log.push(`commented on alert issue #${existing.number}`);
      } else if (message) {
        await ensureLabel(fetchFn, target);
        const created = await github(fetchFn, target, "POST", "/issues", {
          title: message.title,
          body: message.body,
          labels: [ALERT_LABEL],
        });
        log.push(`opened alert issue #${created.number}`);
      } else if (existing) {
        await github(fetchFn, target, "POST", `/issues/${existing.number}/comments`, {
          body: `All commitments were healthy at ${report.checkedAt}. Closing.`,
        });
        await github(fetchFn, target, "PATCH", `/issues/${existing.number}`, {
          state: "closed",
          state_reason: "completed",
        });
        log.push(`closed alert issue #${existing.number}: everything recovered`);
      } else {
        log.push("no alerts, and no open alert issue");
      }
    } catch (error: any) {
      failures.push(`GitHub issue: ${error.message}`);
    }
  }

  if (webhook && message) {
    try {
      const response = await fetchFn(webhook, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ text: `*${message.title}*\n${message.body}` }),
      });
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      log.push("posted to the alert webhook");
    } catch (error: any) {
      // The URL is a credential; never include it in a message.
      failures.push(`webhook: ${error.message}`);
    }
  }

  if (failures.length > 0) {
    throw new Error(`could not deliver the alert: ${failures.join("; ")}`);
  }
  return log;
}
