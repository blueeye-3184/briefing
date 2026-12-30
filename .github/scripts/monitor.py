"""Use completed main-branch run evidence only. Never read report text into summaries."""
from collections import Counter, defaultdict
from datetime import date, datetime, timedelta, timezone
from io import BytesIO
import json
import os
from pathlib import Path
import subprocess
import sys
from zipfile import ZipFile
from zoneinfo import ZoneInfo

KST = timezone(timedelta(hours=9))
PT = ZoneInfo("America/Los_Angeles")
FIRST = date(2026, 12, 31)
END = FIRST + timedelta(days=7)
CAPS = {"gemini-3.6-flash": 5, "gemini-3.5-flash-lite": 20,
        "gemini-3.1-flash-lite": 10, "gemini-2.5-flash-lite": 4}


def api(path):
    return subprocess.check_output(["gh", "api", "repos/" + os.environ["GITHUB_REPOSITORY"] + "/" + path])


def read_history(since):
    # Ignore PR artifacts. Never extract files or execute contents of an artifact.
    runs = json.loads(api("actions/workflows/daily_briefing.yml/runs?branch=main&per_page=100"))["workflow_runs"]
    allowed = {r["id"] for r in runs if r["event"] in ("workflow_dispatch", "schedule")}
    result = []
    for page in range(1, 11):
        batch = json.loads(api(f"actions/artifacts?per_page=100&page={page}"))["artifacts"]
        for item in batch:
            if datetime.fromisoformat(item["created_at"]) < since:
                return result
            run_id = (item.get("workflow_run") or {}).get("id")
            if run_id not in allowed or item["expired"] or not item["name"].startswith(f"briefing-run-artifacts-{run_id}-"):
                continue
            with ZipFile(BytesIO(api(f'actions/artifacts/{item["id"]}/zip'))) as z:
                if "manifest.json" not in z.namelist():
                    continue
                m = json.loads(z.read("manifest.json"))
            if m["run"].get("edition") in ("research", "general"):
                result.append(m)
        if len(batch) < 100:
            break
    return result


def attempts(m):
    # Publication replays the preparation record. Charge only the original calls.
    if not m.get("prepared_run"):
        yield from (r for r in m.get("gemini_attempts", []) if r.get("count_started"))


def counters(history):
    counts = defaultdict(Counter)
    for m in history:
        for r in attempts(m):
            d = datetime.fromisoformat(r.get("request_at") or r["started_at"]).astimezone(PT).date()
            model = r["model"].split("/")[-1]
            c = counts[d, model]
            c["attempts"] += 1
            c["generated"] += int(bool(r.get("generate_started")))
            c["tokens"] += r.get("total_tokens") or 0
            c["429"] += int(r.get("outcome") == "RATE_LIMITED")
            c["503"] += int(r.get("http_status") == 503)
            c["timeout"] += int(r.get("outcome") == "TIMEOUT")
    return counts


def budget(history, now, edition):
    counts = counters(history)
    result = {}
    for model, maximum in CAPS.items():
        c = counts[now.astimezone(PT).date(), model]
        # Keep capacity for next morning. The evening author uses Lite first.
        cap = maximum if edition == "research" else maximum // 2
        if edition == "general" and model == "gemini-3.6-flash":
            cap = 0
        result[model] = 0 if c["429"] else max(0, cap - c["attempts"])
    return result


def report(history, now):
    lines = ["# 브리핑 운영 관찰", "", f"집계 시각 {now.isoformat(timespec='minutes')} · 한국 시간",
             "", "| 날짜 | 판 | 게시 상태 | 첫 확인 지연(분) | 검증 | 대기 줄 | 실패 실행 | 작성 / 검토 |",
             "|---|---|---|---:|---|---:|---:|---|"]
    published = missing = duplicate = pending = 0
    for i in range(7):
        day = FIRST + timedelta(days=i)
        for edition, hour in (("research", 8), ("general", 18)):
            due = datetime(day.year, day.month, day.day, hour, 17, tzinfo=KST)
            group = [m for m in history if m["run"].get("report_date") == str(day)
                     and m["run"]["edition"] == edition and not m["run"].get("preview")]
            done = sorted([m for m in group if m["run"]["status"] == "PUBLISHED_TEXT"
                           and m["notion"].get("page_id_hash")], key=lambda m:m["run"]["finished_at"])
            failed = sum(m["run"]["status"] == "FAILED" for m in group)
            delay, v, pair = "-", {}, "-"
            if done:
                published += 1
                dup = len({m["notion"]["page_id_hash"] for m in done}) > 1
                duplicate += int(dup)
                state = "페이지 중복" if dup else "재조회 확인"
                m = next((item for item in done if item.get("verification")), done[0])
                v = m.get("verification", {})
                pending += int(v.get("pending_lines", 0) or 0)
                delay = int((datetime.fromisoformat(done[0]["run"]["finished_at"]) - due).total_seconds()/60)
                if m.get("semantic_review"):
                    pair = " / ".join(str(m["semantic_review"].get(k) or "-") for k in ("author_model", "reviewer_model"))
            elif now < due + timedelta(minutes=30):
                state = "예정 또는 처리 중"
            else:
                state = "게시 증빙 없음"
                missing += 1
            lines.append(f'| {day} | {edition} | {state} | {delay} | {v.get("status","-")} | {v.get("pending_lines","-")} | {failed} | {pair} |')
    lines += ["", f"게시 확인 {published}/14 · 증빙 누락 {missing} · 중복 {duplicate} · 원문 대기 {pending}줄",
              "", "## 모델 사용량", "", "태평양 날짜 기준. 이 저장소의 미리보기와 실패 요청도 포함한다. 토큰은 응답이 남은 건만 합산한다.",
              "", "| PT | 모델 | 토큰 확인 | 생성 | 응답 토큰 합계(입력 포함) | 429 | 503 | 시간 초과 |",
              "|---|---|---:|---:|---:|---:|---:|---:|"]
    scoped = [m for m in history if str(FIRST) <= m["run"].get("report_date","") < str(END)]
    counts = counters(scoped)
    for (day, model), c in sorted(counts.items()):
        lines.append(f'| {day} | {model} | {c["attempts"]} | {c["generated"]} | {c["tokens"]} | {c["429"]} | {c["503"]} | {c["timeout"]} |')
    lines += ["", "## 전환과 장애", "", "| 대상일 | 판 | 실행 | 모델별 시도 | 상태 |", "|---|---|---|---|---|"]
    for m in sorted(scoped, key=lambda x:x["run"]["started_at"]):
        run = m["run"]
        trace = [r["model"].split("/")[-1]+" "+r["outcome"] for r in m.get("gemini_attempts",[]) if not m.get("prepared_run")]
        if trace or run["status"]=="FAILED":
            lines.append(f'| {run["report_date"]} | {run["edition"]} | {run.get("run_id","-")} | {" → ".join(trace)} | {run["status"]} |')
    lines += ["", "## 후속 조치"]
    if missing or duplicate:
        lines.append("- 누락 회차의 실행 로그와 Notion을 먼저 대조하고 중복 원인을 확인한 뒤 누락만 복구한다.")
    if pending:
        lines.append("- 원문 대기 문장을 원자료와 대조한 뒤 연구에 인용한다.")
    for model in sorted({model for (_,model),c in counts.items() if c["429"]}):
        lines.append(f"- {model}의 429 발생 시점과 대체 모델 전환을 점검한다.")
    if now.date() >= END:
        lines.append("- 관찰 기간 종료. 판정 오류와 지연을 검토한 뒤 다음 운영 설정을 결정한다.")
    else:
        lines.append("- 관찰 중. 아직 도래하지 않은 회차는 누락에서 제외한다.")
    return "\n".join(lines)+"\n"


if __name__ == "__main__":
    now = datetime.now(KST)
    if sys.argv[1:] == ["budget"]:
        since = now.astimezone(PT).replace(hour=0, minute=0, second=0, microsecond=0)
        limits = budget(read_history(since), now, os.environ["BRIEFING_EDITION"])
        with open(os.environ["GITHUB_ENV"], "a") as f:
            print("MODEL_BUDGET=" + json.dumps(limits), file=f)
        print("Internal attempt limits", limits)
    else:
        since = datetime(2026,12,30,17,tzinfo=KST)
        text = report(read_history(since), now)
        Path("observation.md").write_text(text, encoding="utf8")
        print(text)
