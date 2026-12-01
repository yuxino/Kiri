import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { PLATFORM_LABELS, platformLabelsFromIssueBody } from "./issue-platform-labels.mjs";

const root = dirname(fileURLToPath(import.meta.url));
const repositoryRoot = join(root, "..");
const readText = (path) => readFileSync(path, "utf8").replaceAll("\r\n", "\n");
const template = (name) =>
  readText(join(repositoryRoot, ".github", "ISSUE_TEMPLATE", name));

test("bug and feature forms set a real issue type and an existing kind label", () => {
  const bug = template("bug_report.yml");
  const feature = template("feature_request.yml");
  assert.match(bug, /^type: Bug$/m);
  assert.match(bug, /^labels: \["bug"\]$/m);
  assert.match(feature, /^type: Feature$/m);
  assert.match(feature, /^labels: \["enhancement"\]$/m);
  assert.doesNotMatch(bug, /^type: bug$/m);
  assert.doesNotMatch(feature, /^type: feature$/m);
});

test("platform choices include Linux and only map to existing platform labels", () => {
  const notSpecific = "不限定单一平台 / Not specific to one platform";
  for (const name of ["bug_report.yml", "feature_request.yml"]) {
    const source = template(name);
    const options = [...source.matchAll(/^ {8}- (.+)$/gm)].map((match) => match[1]);
    assert.deepEqual(options, ["macOS", "Windows", "Linux", notSpecific]);
  }
  assert.deepEqual(
    [...PLATFORM_LABELS.keys()],
    ["macOS", "Windows", "Linux"],
  );
  assert.equal(PLATFORM_LABELS.has(notSpecific), false);
  assert.equal(template("bug_report.yml").includes("required: true"), true);
  assert.match(template("feature_request.yml"), /id: platform[\s\S]*required: false/);
});

test("the existing question template stays freeform and now sets its label", () => {
  const source = template("question.md");
  assert.match(source, /^name: 提问与交流 \/ Questions & chat$/m);
  assert.match(source, /^about: 想问就问，分享想法也欢迎。 \/ Ask a question or share a thought\.$/m);
  assert.match(source, /^labels: question$/m);
  assert.match(source, /想问什么、想聊什么，直接写就好。背景信息按需补充。/);
  assert.match(source, /Ask a question or share a thought in your own words\. Add context if it helps\./);
  assert.equal(template("config.yml"), "blank_issues_enabled: true\n");
});

test("the label workflow only adds allowlisted platform labels from new issues", () => {
  const workflow = readText(join(repositoryRoot, ".github", "workflows", "issue-platform-labels.yml"));
  assert.match(workflow, /issues:\n\s+types:\s+\[opened\]/);
  assert.match(workflow, /issues:\s+write/);
  assert.match(workflow, /node scripts\/issue-platform-labels\.mjs/);
  assert.doesNotMatch(workflow, /pull_request:/);
});

test("a platform section becomes the matching labels, including Linux", () => {
  const body = [
    "### 平台 / Platform",
    "",
    "- Windows",
    "- Linux",
    "",
    "### 复现步骤 / Steps to reproduce",
    "",
    "1. On macOS, open Kiri",
  ].join("\n");
  assert.deepEqual(platformLabelsFromIssueBody(body), [
    "platform: Windows",
    "platform: Linux",
  ]);
});

test("a single selected platform and a not-specific choice are both handled", () => {
  assert.deepEqual(
    platformLabelsFromIssueBody("### 平台 / Platform\n\nLinux\n"),
    ["platform: Linux"],
  );
  assert.deepEqual(
    platformLabelsFromIssueBody(
      "### 平台 / Platform\n\n- 不限定单一平台 / Not specific to one platform\n",
    ),
    [],
  );
  assert.deepEqual(
    platformLabelsFromIssueBody("### 平台 / Platform\n\n_No response_\n"),
    [],
  );
});

test("question text and blank issues do not invent a platform label", () => {
  const question = template("question.md");
  assert.deepEqual(platformLabelsFromIssueBody(question), []);
  assert.deepEqual(platformLabelsFromIssueBody("Linux Windows macOS"), []);
  assert.deepEqual(platformLabelsFromIssueBody(""), []);
  assert.deepEqual(platformLabelsFromIssueBody(null), []);
});
