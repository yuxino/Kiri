import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

/** Heading produced by the issue forms' platform dropdown. */
export const PLATFORM_SECTION = "平台 / Platform";

/**
 * Option text from the forms, mapped to labels that already exist on the
 * repository. Any other option, including "not specific to one platform",
 * is intentionally left unlabeled.
 */
export const PLATFORM_LABELS = new Map([
  ["macOS", "platform: macOS"],
  ["Windows", "platform: Windows"],
  ["Linux", "platform: Linux"],
]);

/**
 * Read the platform section GitHub writes into an issue body and return the
 * matching labels. Text outside that section is ignored, so a step that
 * mentions Linux does not become a label.
 */
export function platformLabelsFromIssueBody(body) {
  if (typeof body !== "string" || body.length === 0) return [];
  const lines = body.split(/\r?\n/);
  const start = lines.findIndex((line) => line.trim() === `### ${PLATFORM_SECTION}`);
  if (start < 0) return [];

  const selected = [];
  for (const line of lines.slice(start + 1)) {
    const trimmed = line.trim();
    if (trimmed.startsWith("### ")) break;
    if (!trimmed || trimmed === "_No response_") continue;
    const value = trimmed.replace(/^[-*]\s+/, "");
    const label = PLATFORM_LABELS.get(value);
    if (label && !selected.includes(label)) selected.push(label);
  }
  return selected;
}

function applyPlatformLabels() {
  const eventPath = process.env.GITHUB_EVENT_PATH;
  if (!eventPath) throw new Error("GITHUB_EVENT_PATH is required");
  const event = JSON.parse(readFileSync(eventPath, "utf8"));
  const issue = event.issue;
  if (!issue || issue.pull_request) return;
  const labels = platformLabelsFromIssueBody(issue.body ?? "");
  if (labels.length === 0) {
    console.log("No platform selection to label.");
    return;
  }
  const repository = process.env.GITHUB_REPOSITORY;
  if (!repository) throw new Error("GITHUB_REPOSITORY is required");
  console.log(`Adding labels: ${labels.join(", ")}`);
  execFileSync(
    "gh",
    [
      "api",
      "--method",
      "POST",
      `repos/${repository}/issues/${issue.number}/labels`,
      "--input",
      "-",
    ],
    {
      input: JSON.stringify({ labels }),
      stdio: ["pipe", "inherit", "inherit"],
    },
  );
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  applyPlatformLabels();
}
