#!/usr/bin/env bash
# 실시간 시계, GitHub API, Slack 웹훅을 대체합니다.
set -eu
export TZ=KST-9 GITHUB_REPOSITORY=test/repo GITHUB_RUN_ID=1 GITHUB_SERVER_URL=https://example.invalid
export GITHUB_STEP_SUMMARY
GITHUB_STEP_SUMMARY=$(mktemp)
trap 'rm -f "$GITHUB_STEP_SUMMARY"' EXIT
unset SLACK_WEBHOOK_URL MONTH ALERT_RECORD
gh() { echo '2026-12-28T23:17:00Z'; }
date() {
  if [[ "$1" == +%s ]]; then echo "$NOW"; else command date "$@"; fi
}
due=$(command date -d "2026-12-29 08:17:00" +%s)
check() {
  : > "$GITHUB_STEP_SUMMARY"
  (source .github/scripts/notify.sh) >/dev/null
  grep -Fq "$1" "$GITHUB_STEP_SUMMARY"
}
PHASE=start
GITHUB_EVENT_NAME=schedule
NOW=$((due+899))
check '지연 14분 59초'
if grep -Fq '⚠️' "$GITHUB_STEP_SUMMARY"; then exit 1; fi
NOW=$((due+900))
check '⚠️ 15분 이상 지연'
grep -Fq '2026-12-29 브리핑' "$GITHUB_STEP_SUMMARY"
GITHUB_EVENT_NAME=workflow_dispatch
REPORT_DATE=2026-12-15
check '2026-12-15 브리핑'
if grep -Fq '지연' "$GITHUB_STEP_SUMMARY"; then exit 1; fi
PHASE=finish
BUILD=success
PUBLISH=success
DETAIL="검증 PENDING · 오류 0건 · 대기 3줄"
check '✅ 성공'
grep -Fq "$DETAIL" "$GITHUB_STEP_SUMMARY"
PUBLISH=failure
DETAIL="검증 BLOCKED · 오류 2건 · 대기 0줄"
check '게시 작업 실패'
grep -Fq "$DETAIL" "$GITHUB_STEP_SUMMARY"
unset DETAIL
BUILD=failure
check 'Rust 검사 실패'
BUILD=cancelled
check '취소'
SLACK_WEBHOOK_URL=https://example.invalid/mock
jq() { echo '{}'; }
curl() { echo '410'; }
check 'HTTP 410'
curl() { echo '200'; }
check 'HTTP 200'
curl() { return 7; }
check '연결 실패'
MONTH=2026-12
PHASE=start
GITHUB_EVENT_NAME=schedule
NOW=$(command date -d "2027-01-02 10:52:00" +%s)
check '2026-12 월간 브리핑'
grep -Fq '15분 이상 지연' "$GITHUB_STEP_SUMMARY"
grep -Fq '예약 10:37 · 지연 15분 0초' "$GITHUB_STEP_SUMMARY"
echo 'Slack event checks passed'
