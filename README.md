# 일일 건축·부동산 브리핑

매일 한국 시간 08:17에 요일별 주제의 오픈액세스 자료를 수집하고, Gemini로 한국어 브리핑을 작성해 Notion에 게시합니다. 실제 시작 시각은 GitHub Actions 예약 대기 시간에 따라 달라집니다.

## 운영 결과

예약 실행은 GitHub 실행 생성 시각을 한국 시간으로 바꾼 뒤 가장 최근의 08:17을 대상일 기준으로 사용합니다. 새벽 실행은 전날을 처리하고 같은 실행의 재시도는 최초 생성 시각을 사용합니다. 하루 이상 지연되면 원래 예약일을 판별할 수 없습니다. 수동 실행은 지정일 또는 한국 시간 오늘을 사용합니다.

예약 실행의 Summary와 manifest.json에 추정 예약 시각, 생성 지연, 전날 게시본 확인 결과를 기록합니다. 지연이 60분 이상이거나 전날 게시본이 없거나 조회에 실패하면 Actions에 경고합니다. 전날 조회 오류는 당일 발행을 막지 않습니다. 누락이 확인된 날짜만 수동 실행의 `report_date`로 복구합니다.

Gemini 본문이 11,000자를 넘으면 같은 모델에서 최대 두 번 축약합니다. 두 번째 축약도 초과하면 게시를 중단합니다. Notion 재조회에서 링크가 다르면 블록 번호와 링크 순번을 로그에서 확인합니다. `VERIFY_PENDING` 상태에서는 기존 페이지를 먼저 점검합니다.

[최근 예약·수동 실행](https://github.com/blueeye-3184/briefing/actions/workflows/daily_briefing.yml)의 **Summary**에서 주제, 실행 결과, 검색 상태, 게시 상태를 확인할 수 있습니다. 상세 실행 기록은 같은 화면의 `briefing-run-artifacts`에 있습니다. `PUBLISHED_TEXT`는 Notion 게시본 확인까지 마친 상태입니다.

## 저장소 안내

| 경로 | 내용 |
|---|---|
| [src](src/) | Rust 실행 코드. 학술 검색, Gemini 생성, Notion 게시, 실행 기록 |
| [resources](resources/) | 요일별 공식 자료 정책, 발행 기관, Gemini 작성 지침 |
| [tests](tests/) | 원본 응답 fixture 및 회귀 검사 |
| [docs/incidents](docs/incidents/) | 운영 장애 분석과 복구 기록 |
| [docs/history](docs/history/) | 릴리스, 검증 및 의사결정 기록 |
| [docs/governance](docs/governance/) | 운영 기준과 표준 절차 |
| [docs/handoffs](docs/handoffs/) · [docs/operations](docs/operations/) | 이전 작업 인계와 지시서 |

## 실행

Rust 버전은 `rust-toolchain.toml`, 라이브러리 버전은 `Cargo.lock`에서 고정합니다. 저장소 루트에서 실행합니다.

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
```

| 명령 (`cargo run --locked --` 뒤에 입력) | 동작 |
|---|---|
| `title 2026-12-07` | 지정일의 제목을 오프라인으로 확인 |
| `inspect 2026-12-07` | Notion에서 지정일 게시본과 참고문헌을 읽기 전용으로 확인 |
| `preview 2026-12-07` | 자료 조회 및 Gemini 생성 후 로컬 미리보기 저장. Gemini 사용량 발생 |
| `run` · `run 2026-12-07` | 한국 기준 오늘 또는 지정일 한 건을 게시하고 재조회 |
| `official 2026-12-07` | 공식 통계·공고를 조회하고 정책별 검증 결과를 JSON으로 출력 |
| `release --version v10.0.0 --desc "변경 내용" --dry-run` | 릴리스 예행연습 |
| `pre-push` | 소스와 릴리스 문서의 동시 변경 및 테스트 검증 |

운영에는 `GEMINI_API_KEY`, `NOTION_TOKEN`, `PARENT_PAGE_ID`가 필요합니다. Slack 알림과 OpenAlex 요청자 설정은 선택 사항입니다. 키는 GitHub Actions Secrets 또는 로컬 `.env`에 저장합니다. [설정 예시](.env.example)

## 누락분 복구

Actions의 **Run workflow**에서 기본 브랜치와 `report_date`를 지정합니다. 기존 월·주 폴더에서 대상일 페이지를 먼저 확인합니다. 완성본이 있으면 해당 페이지를 사용하며, 부분 작성본이나 같은 제목의 중복본이 있으면 해당 단계에서 멈춥니다. 새 페이지는 본문 블록과 링크를 다시 읽어 비교합니다.

운영 코드는 검색 결과, Gemini의 모델·시도 유형·소요 시간, Notion 최종 상태를 manifest에 기록합니다. 생성 단계는 최대 10분의 예산을 공유합니다. 롤백 시 이전 버전의 자동 발행을 먼저 정지하고, 검증된 커밋을 복원한 뒤 해당 일자의 게시 상태를 확인합니다.

새 게시본은 전송 전 블록 종류, 텍스트, 링크 적용 범위로 계산한 SHA-256을 manifest의 `notion.expected_body_sha256`에 기록합니다. `inspect` 출력의 `body_sha256`과 비교해 게시 후 변경 여부를 확인할 수 있습니다.
