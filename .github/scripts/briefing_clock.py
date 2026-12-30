"""Schedule the existing daily workflow from GitHub, using Korean civil time."""
import json
import os
import subprocess
import sys
import time
from datetime import datetime, timedelta, timezone

KST = timezone(timedelta(hours=9))
WORKFLOW = "daily_briefing.yml"


def now():
    return datetime.now(KST)


def gh(*args):
    return subprocess.check_output(["gh", *args], text=True, encoding="utf-8")


def history():
    return json.loads(gh("run", "list", "--workflow", WORKFLOW, "--branch", "main",
                         "--limit", "50", "--json",
                         "event,displayTitle,createdAt,status,conclusion"))


def covered(runs, due, phase, edition="research"):
    day = due.date().isoformat()
    prefix = ("준비 " if phase == "prepare" else "게시 publish ") + day + " ·"
    prefix = edition + " " + prefix
    for run in runs:
        if run["status"] == "completed" and run["conclusion"] != "success":
            continue
        if run["event"] == "workflow_dispatch" and run["displayTitle"].startswith(prefix):
            return True
        if phase == "publish" and run["event"] == "schedule" and run["displayTitle"].startswith(edition+" "):
            created = datetime.fromisoformat(run["createdAt"].replace("Z", "+00:00"))
            if due <= created < due + timedelta(days=1):
                return True
    return False


def dispatch(phase, day, edition):
    print(gh("workflow", "run", WORKFLOW, "--ref", "main", "-f", f"phase={phase}", "-f", f"edition={edition}",
             "-f", f"report_date={day}").strip())


def clock(start, current, wait, read, send, edition="research"):
    morning = edition == "research"
    day = start.date()
    due = start.replace(hour=8 if morning else 18, minute=17, second=0, microsecond=0)
    if start < start.replace(hour=2 if morning else 12, minute=53, second=0, microsecond=0):
        raise RuntimeError("Outside the schedule")
    for phase, target in [
        ("prepare", due.replace(hour=6 if morning else 17, minute=0 if morning else 10)),
        ("publish", due),
        ("check", due.replace(minute=30)),
    ]:
        remaining = (target - current()).total_seconds()
        if remaining > 0:
            print("Waiting until", target.isoformat())
            wait(remaining)
        stamp = current()
        if stamp.date() != day:
            raise RuntimeError("Date changed during clock run")
        if phase == "prepare" and stamp >= due - timedelta(minutes=12):
            print("Late start. Publish will collect if needed.")
            continue
        if phase == "check" and stamp < last_request + timedelta(minutes=2):
            wait((last_request + timedelta(minutes=2) - stamp).total_seconds())
            if current().date() != day:
                raise RuntimeError("Date changed during recovery")
        mode = "publish" if phase == "check" else phase
        if phase == "publish":
            last_request = stamp
        try:
            if covered(read(), due, mode, edition):
                print(phase, "already running or successful")
            else:
                print(phase, "request", day)
                send(mode, day.isoformat(), edition)
        except (subprocess.CalledProcessError, json.JSONDecodeError):
            if phase == "check":
                raise
            print(f"::warning::{phase} request failed. Continuing to next slot.")


def test():
    due = datetime(2026, 12, 31, 8, 17, tzinfo=KST)
    run = dict(event="workflow_dispatch", displayTitle="research 게시 publish 2026-12-31 · 브리핑 #1",
               status="completed", conclusion="success")
    assert covered([run], due, "publish")
    assert not covered([run], due, "prepare")
    assert not covered([run], due + timedelta(days=1), "publish")
    assert covered([dict(run, status="in_progress", conclusion="")], due, "publish")
    assert not covered([dict(run, conclusion="failure")], due, "publish")
    assert covered([dict(run, event="schedule", createdAt="2026-12-30T23:17:00Z")], due, "publish")
    for hour, minute, done, expected in [
        (2, 53, True, ["prepare0600", "publish0817"]),
        (7, 12, False, ["prepare0712", "publish0817", "publish0830"]),
        (8, 10, True, ["publish0817"]),
        (9, 22, False, ["publish0922", "publish0924"]),
    ]:
        tick = due.replace(hour=hour, minute=minute)
        calls = []

        def advance(seconds):
            nonlocal tick
            tick += timedelta(seconds=seconds)

        def read():
            return [run] if done and any(s.startswith("publish") for s in calls) else []

        clock(tick, lambda: tick, advance, read,
              lambda mode, day, edition: calls.append(mode + tick.strftime("%H%M")))
        assert calls == expected, calls
    assert not covered([run], due, "publish", "general")
    tick = due.replace(hour=12,minute=53)
    calls = []
    clock(tick,lambda:tick,advance,lambda:[run],
          lambda mode,day,edition:calls.append(edition+mode+tick.strftime("%H%M")), "general")
    assert calls == ["generalprepare1710","generalpublish1817","generalpublish1830"]


if __name__ == "__main__":
    if sys.argv[1:] == ["--test"]:
        test()
    elif os.getenv("GITHUB_EVENT_NAME") == "schedule":
        clock(now(), now, time.sleep, history, dispatch, os.environ["CLOCK_EDITION"])
    else:
        print("Read-only check. Recent workflow runs:", len(history()))
        print("KST:", now().isoformat())
