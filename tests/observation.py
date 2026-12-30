"""Offline fixtures. No tokens, remote requests or publication."""
from pathlib import Path
import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / ".github/scripts"))
from monitor import budget, report, counters, datetime, PT, FIRST, END

def check():
    def at(day,hour):
        return datetime.fromisoformat(f"{day}T{hour}:00:00+09:00")
    for day, hour in [("2026-12-31",17),("2027-06-01",16)]:
        assert at(day,hour).astimezone(PT).hour==0
        assert at(day,hour-1).astimezone(PT).hour==23
    model="gemini-3.6-flash"
    row={"model":"models/"+model,"count_started":True,"generate_started":True,
         "request_at":at(FIRST,17).isoformat(),"outcome":"RATE_LIMITED"}
    m={"run":{"started_at":at(FIRST,17).isoformat(),"edition":"general","report_date":str(FIRST),"status":"PREPARED"},
       "gemini_attempts":[row]}
    pub={**m,"run":{**m["run"],"status":"PUBLISHED_TEXT","finished_at":at(FIRST,19).isoformat()},
         "notion":{"page_id_hash":"a"},"prepared_run":m["run"]}
    hist=[m,pub]
    assert sum(c["attempts"] for c in counters(hist).values())==1
    assert budget(hist,at("2027-01-01","06"),"research")[model]==0
    assert budget(hist,at("2027-01-01",17),"research")[model]==5
    assert "게시 확인 1/14 · 증빙 누락 13 · 중복 0" in report(hist+[pub],at(END,10))
    assert "중복 1" in report(hist+[{**pub,"notion":{"page_id_hash":"b"}}],at(END,10))
    assert "증빙 누락 0" in report([],at(FIRST,"06"))
    assert "게시 확인 0/14" in report([{**pub,"run":{**pub["run"],"preview":True}}],at(END,10))
    print("Observation checks passed")

check()
