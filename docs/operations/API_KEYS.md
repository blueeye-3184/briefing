# 브리핑 API 인증키 발급 및 설정 매뉴얼

2026-12-29 기준 · Windows PowerShell · 일일 건축·부동산 브리핑

**먼저 프로젝트 최상위 폴더의 `.env`를 열고 맨 아래 네 줄에 발급받은 키를 입력하세요.** 기존 Gemini와 Notion 설정은 그대로 둡니다. 키가 없는 기관은 빈칸으로 두어도 됩니다.

## 1. 기관별 인증키 신청

| 용도 | 신청 경로 | `.env` 항목 |
|---|---|---|
| 국내 학술논문 검색 | [KCI Open API 인증키 신청·관리](https://www.kci.go.kr/kciportal/po/openapi/openApiKeyRequest.kci) | `KCI_API_KEY` |
| 구미·김천 아파트 매매 자료 | [공공데이터포털 국토교통부 아파트 매매 실거래가 자료](https://www.data.go.kr/data/15126469/openapi.do) | `DATA_GO_KR_API_KEY` |
| 지역별 주택·인구 통계 | [KOSIS 공유서비스](https://kosis.kr/openapi/index/index.jsp) | `KOSIS_API_KEY` |
| 주택가격지수 등 부동산 통계 | [한국부동산원 R-ONE 개발 가이드](https://www.reb.or.kr/r-one/portal/openapi/openApiDevPage.do) | `REB_API_KEY` |

### KCI

1. KCI에 로그인합니다. 개인회원 가입이 필요하면 [KCI 로그인 안내](https://www.kci.go.kr/kciportal/po/member/loginForm.kci?returnUrl=check%2Flogin.jsp)에 따라 KRI에서 가입합니다.
2. **KCI Open API → 인증키 신청/관리**에서 논문 검색 용도로 신청합니다.
3. 발급된 키를 입력합니다. [KCI 검색 시험 화면](https://www.kci.go.kr/kciportal/po/openapi/openApiConnSearch.kci)에서도 논문 검색을 확인할 수 있습니다.

#### KCI 신청서의 IP 입력란

신청 화면에서 **API 호출 IP 또는 서버 IP**를 요구하고 **로컬 PC에서 먼저 시험**할 경우, 시험할 네트워크에서 [공인 IPv4 확인](https://api.ipify.org)을 열어 표시된 주소를 신청서에 입력합니다. [ipify](https://www.ipify.org/)는 외부 서비스입니다. VPN이나 학교망을 이용하면 실제 API 요청과 동일한 네트워크 경로인지 확인합니다. PC 내부 주소(예: `192.168.x.x`)나 `127.0.0.1`은 입력하지 않습니다. IP는 `.env`에 추가할 필요가 없습니다.

현재 일일 예약은 GitHub의 표준 `ubuntu-24.04` 실행기를 사용하므로 PC와 출발지 주소가 다르고 고정 IP가 보장되지 않습니다. [GitHub 실행기 네트워크 안내](https://docs.github.com/en/actions/reference/runners/github-hosted-runners#ip-addresses)

KCI 공개 안내에서는 등록 IP 외 호출을 차단하는지 확인할 수 없습니다. **고정 IP가 필수라고 표시되거나 운영 환경을 등록하는 경우**에는 신청 전에 [KCI 담당자](https://www.kci.go.kr/kciportal/po/openapi/openApiKeyRequest.kci)에게 아래 내용을 확인합니다.

> 개인 연구용으로 로컬 PC에서 시험하고 GitHub Actions에서 매일 논문 검색 API를 호출할 예정입니다. 등록 IP에서만 호출할 수 있나요? 유동 IP 사용이나 복수 IP 등록, 발급 후 IP 변경이 가능한가요?

등록 IP만 허용한다면 고정 공인 IP에서 실행할 수 있도록 구성한 뒤 해당 주소를 등록합니다. 그전까지는 KCI 키를 로컬에서만 시험하고 GitHub의 `KCI_API_KEY`는 비워 둡니다. 다른 학술 검색은 계속 실행됩니다.

### 공공데이터포털

1. 위 링크에서 **국토교통부_아파트 매매 실거래가 자료**를 선택합니다. 프로젝트가 사용하는 서비스명은 `RTMSDataSvcAptTrade`입니다.
2. 로그인 후 **활용신청**을 진행하고 마이페이지에서 해당 API의 이용 승인 상태를 확인합니다.
3. 일반 인증키가 두 가지로 표시되면 **Decoding** 값을 입력합니다. 프로그램이 요청을 만들 때 URL 인코딩을 적용합니다.

### KOSIS

1. 공유서비스에 로그인하고 **OPEN API 인증키 신청**을 선택합니다.
2. 발급된 인증키를 입력합니다.
3. [통계자료 개발 가이드](https://kosis.kr/openapi/devGuide/devGuide_0201List.do)에서 필요한 통계표를 찾습니다. 구미시·김천시, 지표명, 단위, 기간을 확인하고 통계표명과 식별자를 따로 메모합니다. 사용자 등록 방식의 `userStatsId`와 인증키는 별개입니다. 인증키가 포함된 요청 URL은 공유하지 않습니다.

### 한국부동산원 R-ONE

1. R-ONE에 로그인하고 **Open API** 메뉴에서 인증키 발급을 신청합니다.
2. **인증키 발급내역**에서 발급된 키를 확인해 입력합니다.
3. 실제 사용할 통계표의 이름과 식별자를 확인합니다. 예를 들어 지역별 아파트 매매가격지수의 주기와 구미·김천 제공 여부를 확인합니다. [공식 가이드](https://www.reb.or.kr/r-one/portal/openapi/openApiDevPage.do)에 따르면 키를 생략하면 표본 데이터가 반환될 수 있습니다.

### 신청서 작성 예시

실제 사용 목적과 일치하는 경우에만 활용합니다.

- **서비스명** — 건축·도시·부동산 연구자료 수집 및 분석
- **활용 목적** — 개인 학술연구를 위해 국내 건축 논문과 구미·김천의 주택·부동산 통계를 수집합니다. 일일 연구 브리핑과 월간 동향 분석에 활용하고 출처를 기록합니다.
- **실행 환경** — 개인 PC와 GitHub Actions에서 자동 수집하고 개인 Notion에 연구 결과를 정리합니다.

## 2. 로컬 PC에 입력

프로젝트 폴더에서 다음 명령으로 기존 파일을 엽니다.

```powershell
Set-Location -LiteralPath 'D:\77.coding\persnoal\00.study\01.briefing'
notepad.exe .env
```

맨 아래에 다음 네 항목이 이미 있습니다. 각 줄의 `=` 오른쪽에 키 하나만 붙여 넣고 UTF-8로 저장합니다. 같은 이름의 줄을 추가하면 안 됩니다.

```dotenv
KCI_API_KEY=
DATA_GO_KR_API_KEY=
KOSIS_API_KEY=
REB_API_KEY=
```

- `.env.example`은 공유용 양식입니다. 실제 키는 `.env`에만 입력합니다. 파일명이 `.env.txt`로 바뀌지 않았는지 확인합니다.
- 키 앞뒤의 공백과 줄바꿈을 제거합니다. 공백이나 `#` 등이 포함된 값은 작은따옴표로 감쌉니다.
- 프로그램은 시작할 때마다 `.env`를 읽습니다. PowerShell에 같은 이름의 환경 변수가 이미 설정돼 있으면 해당 값이 우선합니다.
- 키를 채팅, Notion, 시험 기록, 화면 캡처나 Git 커밋에 포함하지 않습니다. 노출됐다면 발급 기관에서 폐기하고 재발급합니다.

## 3. 키를 화면에 표시하지 않고 점검

프로젝트 폴더에서 아래 PowerShell 명령을 실행합니다. 입력 여부와 중복만 점검하며 실제 인증 성공 여부는 4단계에서 확인합니다.

```powershell
$lines = Get-Content -LiteralPath .env -Encoding UTF8
foreach ($name in 'KCI_API_KEY','DATA_GO_KR_API_KEY','KOSIS_API_KEY','REB_API_KEY') {
    $entries = @($lines | Where-Object { $_ -match "^\s*(export\s+)?$name\s*=" })
    $state = if ($entries.Count -eq 0) { '항목 없음' }
        elseif ($entries.Count -gt 1) { '중복 입력' }
        elseif (($entries[0] -split '=', 2)[1].Trim() -in @('', "''", '""')) { '미입력' }
        else { '입력됨' }
    Write-Output "$name  $state"
}
git check-ignore -v .env
git ls-files -- .env
```

첫 Git 명령에서 `.gitignore`의 제외 규칙이 나오고, 두 번째 Git 명령에서 아무 파일명도 나오지 않아야 합니다. 두 번째 명령에 `.env`가 나오면 커밋과 푸시를 중단하고 추적 상태를 확인합니다.

## 4. 실제 조회 시험

프로젝트 폴더에서 실행합니다. 아래 명령은 외부 API를 호출하고 로컬 결과 파일을 갱신합니다. Gemini 생성, Notion 게시, Slack 전송은 실행하지 않습니다. 기존 시험 기록을 유지하려면 같은 날짜의 파일을 먼저 복사합니다.

```powershell
# 실행 파일이 없거나 코드 변경 후 다시 빌드할 때만 실행
cargo build --release --locked

# 화요일 주제로 학술자료 검색
.\target\release\daily-briefing.exe papers 2026-12-29

# 월요일 주제로 부동산 통계 및 공고 조회
.\target\release\daily-briefing.exe sources 2026-12-28
```

| 확인할 파일 | 확인 항목 |
|---|---|
| `artifacts/paper-review-2026-12-29.json` | `academic_search.discovery.kci_status`와 `kci_count` |
| `artifacts/sources-2026-12-28.json` | `providers`에서 각 기관의 `id`, `reason`, `accepted` |

- KCI의 `ok`는 응답을 해석한 상태입니다. 논문 수가 0일 수도 있습니다. `not_configured`는 미설정, `rate_limited`는 호출 제한입니다. `http_error`, `connection_error`, `invalid_response`는 각각 HTTP 응답, 연결, 응답 형식을 점검합니다.
- 통계 기관의 `기관 API 키 누락`은 파일명과 변수명을 먼저 확인합니다. `기관 접속 실패`나 `기관 응답 형식 오류`는 인증키 오류로 단정할 수 없습니다.
- 명령 전체가 성공해도 일부 기관은 실패할 수 있습니다. 기관별 응답과 실제 지역·기간·단위까지 확인합니다.

### 2026-12-29 로컬 연동 확인 결과

| 기관 | 확인 결과와 다음 점검 |
|---|---|
| KCI | 승인 대기 중. 발급 후 등록 IP에서 논문 검색과 응답 필드 확인 |
| 공공데이터포털 | [공식 XML 응답](https://www.data.go.kr/data/15126469/openapi.do) 처리 확인. 구미·김천 각각 전월 아파트 매매 신고자료 조회 건수 표시 |
| KOSIS | 공식 통계표 `DT_1B040A3`의 총인구수 `T20` 조회 성공. 이 통계표에는 별도 사용자 등록이 필요 없습니다. |
| R-ONE | `SttsApiTblData.do`에서 월간 아파트 매매가격지수 `A_2024_00045` 조회 성공 |

전월 자료가 미발표이거나 두 도시 중 한 곳만 조회되면 그 지표는 제외합니다. 공공데이터포털 건수는 조회 시점에 따라 달라질 수 있습니다. [시험 기록](../incidents/2026-12-29-statistics.md)

## 5. GitHub Actions 예약 실행에 적용

로컬 `.env`는 GitHub에 전달되지 않습니다. 매일 08:17 KST 예약 실행에 사용할 키는 별도로 등록합니다.

1. [브리핑 저장소 Actions Secrets](https://github.com/blueeye-3184/briefing/settings/secrets/actions)를 엽니다.
2. **New repository secret**을 선택합니다.
3. **Name**에 1단계의 변수명을, **Secret**에 키 값만 입력합니다. `이름=`이나 따옴표는 넣지 않습니다.
4. **Add secret**으로 저장합니다. 이미 등록된 키를 바꿀 때는 해당 항목을 수정합니다.
5. 다음 신규 브리핑 실행의 `operation.md`와 `manifest.json`에서 기관별 결과를 확인합니다. 이미 게시가 끝난 날짜는 중복 방지를 위해 검색을 건너뛸 수 있습니다.

[GitHub 공식 Secrets 안내](https://docs.github.com/en/actions/how-tos/write-workflows/choose-what-workflows-do/use-secrets) · [기존 연동 시험과 실패 기록](../incidents/2026-12-29_phase-3-5-test.md)
