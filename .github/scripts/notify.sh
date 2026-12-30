#!/usr/bin/env bash
# GitHub에서 지정한 실행 정보만 사용합니다. Slack 응답 원문은 로그에 남기지 않습니다.
set -eu
export TZ=KST-9
now=$(date +%s)
mode=수동
timing=""
if [[ -n "${MONTH:-}" ]]; then
  [[ "$MONTH" =~ ^[0-9]{4}-(0[1-9]|1[0-2])$ ]] || exit 1
  if [[ "$GITHUB_EVENT_NAME" == schedule ]]; then
    mode=예약
    if [[ "$PHASE" == start ]]; then
      due=$(date -d "$(date -d "$MONTH-01 +1 month" +%Y-%m)-02 10:37:00" +%s)
      delay=$((now-due))
      timing=" · 예약 10:37 · 지연 $((delay/60))분 $((delay%60))초"
      if (( delay >= 900 )); then
        timing=" · ⚠️ 15분 이상 지연$timing"
        echo "::warning::월간 브리핑$timing"
      fi
    fi
  fi
elif [[ "$GITHUB_EVENT_NAME" == schedule ]]; then
  mode=예약
  created=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID" --jq .created_at 2>/dev/null || true)
  if [[ -n "$created" ]]; then
    epoch=$(date -d "$created" +%s)
    hour=8
    if [[ ${BRIEFING_EDITION:-} == general ]]; then hour=18; fi
    REPORT_DATE=$(date -d "@$((epoch-hour*3600-17*60))" +%F)
    due=$(date -d "$REPORT_DATE $hour:17:00" +%s)
    if [[ "$PHASE" == start ]]; then
      delay=$((now-due))
      timing=" · 예약 $hour:17 · 지연 $((delay/60))분 $((delay%60))초"
      if (( delay >= 900 )); then
        timing=" · ⚠️ 15분 이상 지연$timing"
        echo "::warning::브리핑$timing"
      fi
    fi
  else
    timing=" · 예약 시각 대조 실패"
  fi
fi
if [[ -z "${REPORT_DATE:-}" ]]; then REPORT_DATE=$(date +%F); fi
if [[ ! "$REPORT_DATE" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]]; then REPORT_DATE="날짜 확인 필요"; fi
if [[ -n "${MONTH:-}" ]]; then REPORT_DATE="$MONTH 월간"; fi
if [[ "$PHASE" == start ]]; then
  result="▶ 시작"
elif [[ "$BUILD" == cancelled || "$PUBLISH" == cancelled ]]; then
  result="⏹ 취소"
elif [[ "$BUILD" != success ]]; then
  result="❌ Rust 검사 실패"
elif [[ "$PUBLISH" == success ]]; then
  result="✅ 성공"
elif [[ "$PUBLISH" == skipped ]]; then
  result="⏭ 게시 건너뜀"
else
  result="❌ 게시 작업 실패"
fi
edition=""
case "${BRIEFING_EDITION:-}" in
  research) edition="오전 연구 " ;;
  general) edition="오후 종합 " ;;
esac
message="$REPORT_DATE ${edition}브리핑 $result · $mode · $(date -d "@$now" +%T) KST$timing${DETAIL:+ · $DETAIL}"
echo "$message" >> "$GITHUB_STEP_SUMMARY"
link="$GITHUB_SERVER_URL/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID"
status=미설정
if [[ -n "${SLACK_WEBHOOK_URL:-}" ]]; then
  body=$(jq -nc --arg text "$message · <$link|실행 기록>" '{text:$text}')
  if code=$(curl --silent --proto '=https' --max-time 12 --output /dev/null --write-out '%{http_code}' -H 'Content-Type: application/json' --data-binary "$body" "$SLACK_WEBHOOK_URL"); then
    status="HTTP $code"
  else
    status="연결 실패"
  fi
fi
echo "Slack $PHASE · $status" | tee -a "$GITHUB_STEP_SUMMARY"
if [[ -n "${ALERT_RECORD:-}" ]]; then
  printf '# Slack %s · %s\n\n%s\n\n전송 결과 %s\n' "$PHASE" "$GITHUB_RUN_ID" "$message" "$status" > "$ALERT_RECORD"
fi
if [[ "$status" != 'HTTP 200' ]]; then echo "::warning::Slack $PHASE · $status"; fi
