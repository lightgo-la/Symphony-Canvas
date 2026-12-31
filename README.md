# 🚀 Symphony Canvas — Native Multi-Model AI Workflow & Agent Canvas

[![Rust](https://img.shields.io/badge/Rust-2024_Edition-dca282.svg?logo=rust)](https://www.rust-lang.org/)
[![GUI](https://img.shields.io/badge/GUI-egui_%2F_eframe_0.37-007ec6.svg)](https://github.com/emilk/egui)
[![MCP](https://img.shields.io/badge/MCP-2026--07--28_Client_%26_Server-6e56cf.svg)](https://modelcontextprotocol.io/)
[![Tests](https://img.shields.io/badge/Tests-2%2C739_Passing_%2B_60k_QC-2ea043.svg)](#-8-development--quality-assurance)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)

> **A zero-lag, local-first Rust desktop canvas for orchestrating multi-provider LLM pipelines, bidirectional MCP agents, local RAG knowledge bases, dataset evaluation suites, and native Office/HWPX/PDF report generation — engineered to scale smoothly to 5,000+ nodes.**
<img width="2185" height="1107" alt="SymphonyCanvas_0" src="https://github.com/user-attachments/assets/5b77b0b0-7795-4df7-a67d-e72dd6396267" />

<details>
<summary><b>🇰🇷 한국어 요약 (Korean Overview)</b></summary>

<br>


**Symphony Canvas**는 Electron이나 웹 래퍼 없이 순수 **Rust (`egui` / `eframe 0.37`)**로 구현된 로컬 우선(Local-First) 노드형 AI 오케스트레이션 데스크톱 앱입니다.

- **다중 AI 공급자 동시 라우팅:** 노드별로 **Claude, OpenAI, Gemini, DeepSeek, Meta Muse, Gnani.ai, 로컬 Ollama, 오프라인 Mock**을 혼합 배치하고 실행 전 토큰 비용 예측, 예산 상한 차단, 할인 배치(Batch API), 실패/점수 미달 시 상위 모델 계단식 재시도를 지원합니다.
- **녹음 → 문서 자동화:** 캔버스 우클릭 → "음성·동영상 파일 추가"로 녹음이나 동영상을 분석 프롬프트와 연결해 넣을 수 있습니다(동영상은 말소리만 받아 적습니다). 녹음 파일을 창에 놓으면 받아쓰기 엔진(리턴제로·네이버 CLOVA Speech·OpenAI·Gemini·ElevenLabs·Gnani)이 녹취록으로 바꾸고, 이어지는 노드가 회의록을 쓰고 Word 문서로 저장합니다("녹음으로 문서 만들기" 템플릿).
- **웹 영상 보기와 분석:** 유튜브·Vimeo·Dailymotion·TED·영상 파일(mp4 등)·영상이 있는 페이지의 링크를 붙여 넣으면 영상 노드가 됩니다. ▶로 앱 안에서 보고(Windows), "+ 분석"을 누르면 이어진 프롬프트 노드에서 Claude·OpenAI·Gemini·DeepSeek·Meta·Ollama 등 어떤 AI로든 물어볼 수 있습니다. Gemini는 영상을 직접 보고, 다른 AI는 영상 파일의 장면 그림과 받아 적은 말소리로 답합니다. 유튜브는 Gemini 키가 있으면 Gemini가 대신 보고 적은 기록으로, 없으면 붙여 넣은 대본으로 답합니다. TED는 약관이 AI 사용을 금지해 보기만 하고, Dailymotion은 브라우저로 열고 붙여 넣은 대본만 분석합니다. 볼 구간을 정할 수 있고, 보거나 듣지 못한 것은 답 맨 앞에 알립니다.
- **바탕화면 위젯:** `F9`를 누르면 다른 프로그램 위에 떠 있는 작은 창이 열립니다. 바로 물어보거나 캔버스의 노드를 골라 `Enter`나 `Ctrl+Enter`로 실행하고 결과를 그 자리에서 봅니다. Windows에서는 다른 프로그램을 쓰다가도 `Alt+Shift+Space`로 부를 수 있고, 복사해 둔 글이나 그림이 함께 붙습니다. 큰 창은 내려놓아도 됩니다.
- **필요하면 알아서 웹 검색:** 키가 있는 검색 API(Tavily·Brave·Serper·DeepSeek)를 설정해 두면, 환율·날씨·최신 버전처럼 지금의 정보가 필요한 질문은 AI가 검색어를 만들고 앱이 찾아 읽은 뒤 출처와 함께 답합니다. 검색이 필요 없는 질문은 그대로 한 번에 답합니다. 설정 → 웹·파일에서 끌 수 있습니다.
- **말로 만드는 AI 어시스트:** 캔버스 위의 둥근 단추(`Ctrl+J`)를 눌러 AI와 대화하면 노드·프롬프트·연결·변수·설정을 만들고 고칩니다. "이 노드를 표로 답하게 해 줘", "실패한 까닭을 찾아 고쳐 줘"처럼 말하면 되고, 바뀐 것은 답 아래에 한 줄씩 보이며 한 번에 되돌릴 수 있습니다. 삭제와 실행은 사람이 눌러야 하고, 별도 창으로 떼어 다른 프로그램 위에 둘 수 있습니다.
- **28가지 노드 모드:** 모드는 노드가 하는 일(글 만들기, 이미지, 파일, 웹, 흐름 …)만 고릅니다. 조건 분기(`Branch`), 반복(`Map`), 심사(`Judge`), 사람 승인(`Approve`), 하위 캔버스(`SubCanvas`), 파이썬 실행, 데이터 통계 프로파일링을 제공합니다. 요약·번역·이메일 같은 지시는 **+ 문구 넣기**로 프롬프트에 넣어 그대로 보고 고칩니다. 웹 검색은 "일반" 카드에서 필요하면·항상·안 함으로 고릅니다. 예전 모드로 만든 카드는 하던 대로 돕니다.
- **노드 많이 만들기:** 어시스트에 "장마다 카드 40개 만들어 줘"처럼 말하면 개수 제한 없이 나눠서 계획을 만들고, 확인하고 고친 뒤 캔버스에 넣습니다.
- **양방향 MCP & 에이전트 스킬 (`SKILL.md`):** 로컬(`stdio`) 및 원격(`Streamable HTTP`) MCP 서버 호출뿐 아니라 **캔버스 자체를 로컬 MCP 서버 및 웹훅(`/hook`)으로 노출**해 Claude Code 등 외부 에이전트에서 캔버스를 제어할 수 있습니다. SHA-256 매니페스트 승인 기반 `SKILL.md`, 스킬 A/B 벤치마크, 초안 자동 생성을 지원합니다.
- **로컬 하이브리드 RAG·기억·실시간 팩트체크:** 내 문서 폴더(`.docx`, `.xlsx`, `.pptx`, `.hwpx`, `.pdf`, 코드/텍스트)를 로컬 색인해 의미+키워드 결합 검색으로 답변하고, 결과물에 대해 웹 근거 기반 주장별 팩트체크·교차 검증·오류 진단을 수행합니다. 사실 확인은 AI가 따온 문장이 그 출처에 실제로 있는지 앱이 다시 확인하고, 없으면 '맞음'을 '확인 불가'로 내립니다. 견줄 출처가 없는 답은 확인하지 않았다고 적습니다.
- **네이티브 문서 생성 & 보안 신뢰 경계:** 마크다운/표 출력을 실제 **Word(`.docx`), Excel(`.xlsx`), PowerPoint(`.pptx`), 한글(`.hwpx`), PDF, HTML, RTF**로 바로 내보내며, 외부 입력 오염 추적(Taint Tracking) 승인 게이트와 OS 사용자별 키 암호화(Windows DPAPI · macOS 키체인 · Linux 키링)·프로세스 트리 격리를 기본 탑재했습니다.
- **캔버스 메모·텍스트·표·그림:** 캔버스를 우클릭해 메모지·텍스트 상자·표·그림을 놓습니다(캡처는 `Ctrl+V`로 붙여넣기). 텍스트는 마크다운으로 보입니다: 제목·굵게·목록·체크 상자·표·링크·코드·인용을 쓴 대로 보여 주고, 글을 누르면 그 자리에 커서가 놓여 원문을 고칩니다(체크 상자는 누르면 켜지고 꺼지며, 링크는 브라우저로 엽니다. 메모지는 우클릭 메뉴의 '마크다운으로 보기'로 켭니다). 표의 행·열 수와 칸·글의 글자 수에는 제한이 없습니다. 메모지와 텍스트는 줄마다 왼쪽·가운데·오른쪽으로 정렬합니다(입력 중 위에 뜨는 도구 줄은 커서가 있는 줄이나 선택한 줄, 우클릭 메뉴는 글 전체). 표는 작은 스프레드시트처럼 고칩니다: 오른쪽 버튼으로 칸을 끌면 범위가 골라지면서 메뉴가 열려 바로 칸 합치기·줄마다 합치기·칸 나누기·칸별 맞춤(왼쪽/가운데/오른쪽)을 할 수 있고(칸에 입력 중이면 왼쪽 버튼으로 끌어도, 또는 Shift로도 범위를 고릅니다. 표를 옮길 때는 위쪽 띠를 끕니다), 엑셀과 복사·붙여넣기, 정렬·거르기, 칸 색, 합계·평균 줄, 경계 두 번 클릭으로 열 너비 맞추기, CSV·엑셀 파일 저장·가져오기(숫자는 엑셀이 더할 수 있는 값으로). 표를 노드의 프롬프트로 보내거나 AI 답의 표를 캔버스에 놓을 수 있고, 크게 축소한 채로 눌러도 그 항목만 원래 크기로 떠서 바로 입력합니다. 표·텍스트·메모지·그림은 저마다 하나의 노드처럼 오른쪽 가장자리의 동그라미를 끌어 프롬프트 노드에 연결합니다: 실행하면 표는 표로, 글은 글로, 그림은 이미지로 함께 전달되고, 내용을 고치면 다음 실행에 반영됩니다. 엑셀·CSV·글·그림 파일을 빈 캔버스에 놓으면 바로 연결할 수 있는 표·메모지·그림이 됩니다(2MB가 넘는 표 파일은 데이터 분석 노드). 캔버스 전체는 PNG 그림으로 저장합니다.
- **평가 노드와 평가 스위트:** 평가 노드는 후보 답과 함께 그 노드가 받은 질문과 근거를 보고 채점합니다. 통과 점수에 못 미치면 카드와 상태줄에 알리고, '통과하지 못하면 여기서 멈춤'을 켜면 뒤 노드를 실행하지 않습니다. 평가 스위트는 숫자(오차 허용)·JSON 필수 항목·AI 채점을 포함한 검사로 데이터 파일의 행마다 답을 채점합니다.
- **회사 양식 채우기:** 저장 노드에 회사의 Word·Excel 양식(`.docx`·`.dotx`·`.xlsx`·`.xltx`)을 붙이면 `{{이름}}` 자리에 답의 값을 넣은 새 파일을 만듭니다(양식 파일은 바뀌지 않습니다). `{{input}}`은 글 전체, `{{본문}}`은 JSON을 뺀 글, `{{고객.이름}}`은 JSON의 값, `{{표}}`는 답의 표이고, 행에 `{{#항목}}…{{/항목}}`을 쓰면 항목 수만큼 행을 넣습니다. 엑셀 수식은 옮겨 맞추고 결과를 다시 계산해 파일에 넣습니다. 노드 설정에서 양식의 자리와 채워지는지, 비는 자리가 몇 개인지를 미리 보고, 자리에 맞는 JSON 추출 노드를 한 번에 넣을 수 있습니다.
- **답 고치기:** 카드의 답을 큰 창에서 고칩니다. 표는 칸 단위로 고치고, 저장한 파일을 Word·Excel에서 고쳤으면 다시 읽어 오고, 고칠 내용을 AI에 시킬 수 있습니다. 적용하면 뒤 노드만 다시 돌릴 수 있고, AI의 답은 '이전 출력'에 남습니다. 출력 한도에서 잘린 답은 표시되고, 끊긴 곳부터 이어서 받을 수 있습니다.
- **샘플·보관함:** 저장해 둔 계획과 녹음으로 문서 만들기, 그리고 API 키 없이도 바로 돌아가는 예시 계획 11개(분기·승인·반복·기억)가 한 창에 있습니다.
- **아이콘 레일 화면과 34개 언어:** 왼쪽 레일(실행·파일·노드·화면·설정)과 오른쪽 레일(결과·선택 노드·AI 분석·공유)이 기능을 카드·타일 페이지로 펼치고, 모든 기능 창이 같은 틀을 씁니다. 화면은 한국어·영어와 중국어(간체·번체)·일본어·스페인어·프랑스어·독일어·베트남어 등 34개 언어로 바꿀 수 있습니다(영어·한국어 외에는 기계 번역).
- **지원 OS:** Windows 10/11 (64비트, x64·ARM64), macOS 11 이상 (Apple Silicon·Intel 공용), Linux 64비트: Ubuntu 22.04 이상, RHEL 9 이상(Rocky·AlmaLinux), Fedora 44 이상, Alpine 3.22 이상, Arch.
- **라이선스:** `Apache-2.0` ([LICENSE](LICENSE), [NOTICE](NOTICE), 제3자 및 내장 폰트 고지 [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt) / 앱 내 **정보 → 오픈소스 라이선스 고지** 탑재).

</details>

---

## ✨ 1. Core Highlights

- **🦀 Pure Rust Native Performance (5,000-Node Scale):** Multi-threaded OS workers communicate with an immediate-mode `egui` canvas over non-blocking channels. Viewport culling, asynchronous font/image decoding, off-thread autosaves, and O(1) lookup tables keep the UI responsive even on 5,000-node graphs.
- **💬 An AI Assistant That Builds the Canvas With You:** Press the round button on the canvas (`Ctrl+J`) and say what you want: it adds nodes with their prompts, links them, rewrites a prompt, sets variables and settings, finds out why a node failed and offers a run with its expected cost. Every change is listed under the answer and one press undoes them all; deleting and running wait for you. It works over the canvas or in a window of its own above other programs ([how to use it](#building-with-the-ai-assistant)).
- **🔀 Multi-Provider Per-Node Routing:** Mix **Anthropic Claude**, **OpenAI (Responses API)**, **Google Gemini**, **DeepSeek**, **Meta Muse API**, **Gnani.ai (Evon)**, **Local Ollama** (zero key, zero cost), and **Offline Mock** within the same canvas. Provider credentials are strictly isolated per endpoint so keys never cross-leak across hosts.
- **🎙️ Recording → Transcript → Document:** Right-click the canvas → "Add audio or video file" for a recording with an analysis prompt linked to it (or the file alone, to link into your own prompt). Of a video only the speech is transcribed, not the picture; on Windows its sound is taken out on this PC first, so only the sound is uploaded. Drop a recording on the window (it goes to the `Transcribe` node that waits for one, or to a new one) and pick a speech-to-text engine (**RTZR**, **NAVER CLOVA Speech**, **OpenAI**, **Gemini**, **ElevenLabs**, or **Gnani**); the nodes after it turn the transcript into minutes and save a Word file. The **"Document from a recording"** template builds that chain in one click.
- **📺 Web Videos, Watched and Asked:** Paste a link from YouTube, Vimeo, Dailymotion, TED, a video file (`.mp4`…) or a page with a video in it, and it becomes a video node. ▶ plays it inside the app (Windows; elsewhere in your browser), and **+ Ask** links a prompt node that asks about it with any AI (Claude, OpenAI, Gemini, DeepSeek, Meta, Ollama…). Gemini watches the video itself; the others work from the scenes and the speech of a video file, or, for YouTube, from Gemini's record of the video or the transcript you paste. Pick the part to look at. What was not seen or heard is said at the start of the answer. TED's talks can only be watched (its terms rule out AI), and Dailymotion's open in your browser.
- **🪟 A Desktop Widget:** `F9` opens a small window that stays above other programs. Ask a question or run a node of the canvas, and read the result there, with the main window out of the way. On Windows `Alt+Shift+Space` calls it from any program, with what you just copied attached ([how to use it](#the-desktop-widget)).
- **🌐 Searches the Web When the Answer Needs It:** With a search API that has a key (Tavily, Brave, Serper or DeepSeek), a prompt about today (a rate, the weather, the newest version) is searched by itself: the AI writes the search words, the app searches and reads the best pages, and the answer comes with its sources. A prompt that needs no search is answered in one call, as before ([how it works](#automatic-web-search)).
- **🧩 28 Node Modes + 3 Batch Engines:** Run graphs in `Parallel`, `Sequential`, or topological `Chain` order. A mode says what a node does, not how to ask for it — including control flow (`Branch`, `Map`, `Judge`, `Approve`, `Wait`, `SubCanvas`), local data science (`DataProfile`, `DataAnswer`), and deterministic transforms (`Template`, `Merge`, `Regex`, `Extract`). Summaries, translations, e-mails and other common asks are ready sentences that **+ Insert a phrase** puts into the prompt, where you can read and change them.
- **🔌 Bidirectional MCP (2026-07-28 Stateless & Legacy):**
  - **MCP Client:** Connects to local `stdio` subprocesses and remote `Streamable HTTP` servers with support for stateless `_meta` requests, `initialize` fallback, server-initiated user elicitation (`askui`), and long-running MCP Tasks.
  - **Canvas as an MCP Server & Webhook:** Exposes `127.0.0.1` Bearer-authenticated MCP tools and `/hook` triggers (with `Origin` CSRF/DNS-rebinding protection) so external coding agents can inspect and run your canvas workflows.
- **🛠️ Agent Skills (`agentskills.io` / `SKILL.md`):** Attach folder-based or MCP-served skills to nodes and agents with **SHA-256 full-manifest approval** (any modified file automatically invalidates approval), side-by-side **Skill A/B benchmarking**, automated `SKILL.md` drafting, blueprint expansion ("Spread into canvas"), and Claude code-execution sandbox skills.
- **📚 Local Hybrid RAG, Canvas Memory & Grounded Live AI:** Index local folders (`.docx`, `.xlsx`, `.pptx`, `.hwpx`, `.pdf`, Markdown, code) for hybrid semantic + lexical retrieval; persist cross-run key-value `Canvas Memory`; run web- and memory-grounded **Fact Checks**, **Dual-AI Cross-Checks** (you pick the second AI), **Executive Reports**, **Error Diagnoses**, and **Run-to-Run Diffs** on live outputs. Results too long for one call are read in parts when you ask for it, the pictures in them can be looked at too, and report charts draw losses below zero and many months as a line.
- **📄 Native Office, Hanword (`.hwpx`) & PDF Generation:** Convert markdown, tables, or JSON directly into styled **Word (`.docx`)**, **Excel (`.xlsx`)**, **PowerPoint (`.pptx`)**, **Korean Hanword (`.hwpx`, KS X 6101)**, **PDF**, **HTML** (CSP-locked), **RTF**, **CSV/TSV**, and **JSON**, complete with a visual **Report Designer**. Slides carry real tables and lists.
- **🧾 Your Company's Word & Excel Forms:** Give a save node a form of your own (`.docx`, `.dotx`, `.xlsx`, `.xltx`) and it saves a filled copy; the form itself is never written to. `{{input}}` is the whole text, `{{body}}` the text without its JSON, `{{customer.name}}` a value of the JSON in it and `{{table}}` its table; a row holding `{{#items}}…{{/items}}` is made once per item, with rows put in where the form has too few. Formulas, names, print areas and charts move along, and the totals are worked out again and kept in the file, so a viewer that does not calculate shows them too. The inspector lists the form's placeholders, says whether the text coming in fills them, and adds a JSON extraction node for them (its fields may be lists: `items[].name`).
- **✏️ Answers You Can Correct:** Open an answer in the editor to change its text or its tables cell by cell, read a saved file back after changing it in Word or Excel, or ask the AI for the change. Apply it and run only the nodes after it; the AI's own answer stays as the previous output. An answer cut off at the output limit says so and can be gone on with from where it stops.
- **🧭 Samples & Library:** Plans you saved, a document from a recording, and 11 built-in plans (branching, approval, loops, memory) start from an example input and run on the offline Mock provider (one of them searches the web).
- **🧪 Local Evaluation Suites, Semantic Versioning & FinOps:** Run dataset-driven regression suites (`{{var.column}}` bindings, deterministic assertions — text, numbers with a tolerance, required JSON fields — and grading by AI), compare run-semantic canvas snapshots, estimate batch token costs upfront, enforce hard USD budget caps, submit 50%-off provider Batch API jobs, and configure escalating model fallback chains.
- **🛡️ Taint-Tracked Security & Accessibility:** **Windows DPAPI**, the **macOS Keychain** or the **Linux keyring** encrypts saved secrets per OS user (or keep keys strictly in volatile RAM); untrusted canvases and external web/file inputs are **taint-tracked** and pause for explicit human approval before any side-effect node (`Http`, `Notify`, `FileWrite`, `SystemWrite`, `Python`); child processes end with their whole tree (**Windows Job Objects**, process groups on macOS and Linux); **54 themes** (20 of them **gradient designs** with white icons), a **UI in 34 languages**, and **AccessKit** screen-reader support come built in.
- **🧭 Icon Rails & Feature Pages:** A left rail (Run, File, Node, View, Settings) and a right rail (Results, Selected node, AI analysis, Share) open each function as a page of cards and tiles beside the canvas; pressing the open icon again folds the page away. Every feature window shares one frame (painted icon header, weighted footer buttons, one Esc/close registry), and narrow windows give room to the canvas first.
- **🖼️ Node Views, Symbols & Free Sizing:** Show a node as the whole card, its prompt only, a picture card, or a bare image without a frame. Every node kind has its own symbol; pick another of 36, use your own image, and write a caption under it. Its name stands above it. Nodes resize by their edges and corner at any zoom, with no upper limit.
- **🗒️ Notes, Text Boxes, Tables & Pictures on the Canvas:** Right-click the canvas to place a sticky note, a text box, a table or a picture (paste a screenshot with `Ctrl+V`). Align a note or a text box line by line, left, center or right: the bar above it while you type puts the line with the cursor or the selected lines on that side, and its right-click menu the whole text. Tables edit like a small spreadsheet: drag with the right button to pick a range and get its menu (join, join row by row, split, align), or pick with Shift; copy and paste with Excel, sort rows, filter them by several values, colour cells, add a sum or average row, double-click a column edge to fit its words, keep the header in sight while a long table is scrolled, and save to or open CSV and Excel files (numbers go in as values Excel adds up, shown as they were typed). Drag the dot at the side of a table, text, note or picture onto a node to send what it holds with the prompt; an Excel, CSV, text or picture file dropped on the empty canvas becomes one, ready to link. Cells copied from a spreadsheet become a table when pasted on the empty canvas. Notes, tables and pictures are picked, moved, copied and deleted together with nodes. A table can also become a node's prompt, and the table in an AI answer can be placed on the canvas. Zoomed far out, a click on a note or table lifts it to full size to type in. The canvas itself saves as one PNG picture.
- **⚡ Keyboard-Driven Canvas:** A searchable command palette, leader-key sequences, letter hints that jump to a card, and a shortcut editor to rebind commands.
- **🔎 Find a Result:** Search the results page or the canvas by title or answer, with the words marked, and double-click an answer to open it in its own window. The run history is searched too, and can show the failed runs only.
- **📈 Big Runs Without Surprises:** A run that calls a paid model for 200 nodes or more asks first: how much, how long at the number of calls it makes at once, and a button each for more at once and for the half-price batch. The expected cost follows how short an answer the prompt asks for, and while it runs the page shows what is still to come, worked out from the nodes that ended.
- **🔢 Only What Was Asked For:** A prompt that asks for a number only or for JSON only passes just that on to the next node: working steps and ```` ``` ```` marks around it are taken off, and one press shows the answer as the AI wrote it. Where it is not clear what the answer is, nothing is touched.
- **📂 Recent Files & Recovery Copies:** The File page lists the canvases you worked on last and the copies the app kept before a risky step. A canvas exports as one `.zip` with its pictures, sounds and attachments and opens again from it on another PC. On Windows the app can open `.symphony` files by double-click and start with Windows (both off at first), and it says so when a scheduled run passed while it was closed.
- **📤 Sharing & Image Export:** Share results to X and LinkedIn as well as by email or clipboard, and save the results as one PNG picture.
- **🌐 34 UI Languages:** Korean, English, Simplified and Traditional Chinese, Japanese, Spanish, French, German, Portuguese, Russian, Italian, Turkish, Vietnamese, Indonesian, Malay, Polish, Ukrainian, Dutch, Filipino, Swahili, Romanian, Czech, Greek, Hungarian, Swedish, Uzbek, Azerbaijani, Danish, Finnish, Norwegian, Slovak, Bulgarian, Croatian and Serbian. The first run follows the system language; each language draws with a system font that has its script (Chinese and Japanese with their own Han shapes). Languages other than Korean and English are machine translations, checked for every key, placeholder and line break; corrections are welcome.

---

## 🏗️ 2. Architecture & Trust Model

```mermaid
flowchart LR
    UI["egui 0.37 Native Canvas<br/>(54 Themes · 34 Languages · AccessKit)"]
    SCHED["Topological Scheduler & Run Control<br/>(Retries · Budget Cap · Cache · Versions)"]
    TAINT["Taint & Approval Gate<br/>(Untrusted Canvas / External Input Guard)"]
    WORKERS["Background OS Worker Threads"]

    UI --> SCHED --> TAINT --> WORKERS

    WORKERS -->|HTTPS / Streaming / Batch API| LLM["Claude · OpenAI · Gemini<br/>DeepSeek · Meta · Gnani · Local Ollama"]
    WORKERS -->|Recordings| STT["Speech to Text<br/>(RTZR · CLOVA Speech · OpenAI<br/>Gemini · ElevenLabs · Gnani)"]
    WORKERS <-->|stdio & Streamable HTTP| MCP_OUT["External MCP Servers & Agent Skills"]
    WORKERS -->|SSRF-Guarded + robots.txt| WEB["Web Search & Crawler<br/>(Brave · Tavily · Serper · DeepSeek · DDG)"]
    WORKERS -->|Hybrid Semantic + Lexical| RAG["Local Knowledge Bases & Memory"]
    WORKERS -->|Process-Tree Isolated| LOCAL["Python · Child-Process PDF Reader<br/>DOCX / XLSX / PPTX / HWPX / PDF Export"]
    WORKERS -->|OTLP/HTTP GenAI Spans| OTEL["OpenTelemetry Collector"]
    WORKERS -->|Completion Alerts| ALARM["Telegram · Discord · WhatsApp"]

    EXT_AGENT["External Coding Agents / Webhooks"] -->|Bearer Auth · 127.0.0.1| MCP_IN["Built-in Canvas MCP Server & /hook"]
    MCP_IN --> SCHED
```

### Security & Reliability Guarantees
| Layer | Protection Mechanism |
|---|---|
| **Credential Storage (`secret.rs`, `store.rs`)** | Session API keys stay in volatile RAM by default. Optional on-disk persistence encrypts keys and tokens for the signed-in user: with **DPAPI** on Windows, and on macOS and Linux with AES-256-GCM under a random key held in the login **Keychain** or the desktop's **keyring** (GNOME Keyring, KWallet). Canvas exports (`for_sharing`) strip all credentials and tokens automatically. |
| **Taint Tracking & Side-Effect Gates (`run.rs`, `sysout.rs`)** | Imported canvases start untrusted, and data fetched from web pages, webhooks, or external files is marked tainted. Tainted data cannot trigger `Http`, `Notify`, `FileWrite`, `SystemWrite`, or `Python` side effects without explicit human approval showing the exact destination/payload. A canvas file that is not trusted yet does not act as a sub-canvas either. |
| **AI Assistant (`assist.rs`)** | The assistant can only fill in a fixed set of fields, and each change is checked against the canvas as it is when the answer comes. It never deletes or runs by itself. An answer that read outside text (web pages, tool output, a canvas from somebody else) changes nothing until you have seen the list, and values that look like keys are masked before anything is sent. |
| **Skill Integrity (`skills.rs`)** | `SKILL.md` approvals are cryptographically bound to the SHA-256 digest and byte size of every file in the skill folder. Bundled scripts never execute silently on the host PC. |
| **Network & SSRF Hardening (`web.rs`, `http.rs`, `mcpserve.rs`)** | Custom DNS resolution blocks loopback, private, link-local, and reserved IPs across redirects (preventing DNS rebinding). Keyed search requests only preserve headers on same-origin redirects. The crawler obeys `robots.txt`. |
| **Fault & Process Isolation (`pdftext.rs`, `proctree.rs`, `instance.rs`)** | One copy of the app runs per save file, so two windows never autosave over each other or resume the same paid run twice. Damaged PDFs are parsed in a sandboxed `--pdf-text` child process with memory/time limits so parser panics never crash the GUI. Every spawned MCP server or Python process tree is attached to a Windows **Job Object** (on macOS and Linux, a process group of its own) and terminated as a whole on cancel or disconnect. |

---

## 🧩 3. Node Run Modes

The list has 28 modes. A switch on the card, **Answer with AI**, turns `DataProfile` into `DataAnswer` and `Knowledge` into `KnowledgeAnswer`.

| Category | Node Modes | Description |
|---|---|---|
| **Core & Multimodal (6)** | `Normal`, `Agent`, `Image`, `Audio`, `Transcribe`, `Python` | Direct LLM generation (with multimodal image/document attachments), multi-step MCP/Skill tool-calling agents, image generation (free through [Pollinations.ai](https://pollinations.ai), or Gemini and OpenAI models with your key: see *Pictures and voices* below), offline speech audio (`.wav`) through the voices installed in Windows or macOS, or eSpeak NG on Linux (or the voices of Gemini, ElevenLabs and Gnani), speech to text for attached recordings and audio nodes (RTZR, CLOVA Speech, OpenAI, Gemini, ElevenLabs, Gnani), and environment-sanitized Python execution (`INPUT` / `INPUTS`). |
| **Flow Control & Composition (7)** | `Branch`, `Map`, `Judge`, `Approve`, `Wait`, `SubCanvas`, `Extract` | Rule/regex/JSON-threshold conditional routing, list/JSON-array fan-out (`{{item}}`), criteria scoring with automatic feedback retries & model escalation, human-in-the-loop edit/approval checkpoints, timed delays, nested saved-canvas execution, and schema-enforced JSON extraction. |
| **Deterministic & Local Data (5)** | `DataProfile`, `DataAnswer`, `Template`, `Merge`, `Regex` | Zero-hallucination local statistical profiling of CSV/TSV/XLSX/JSON tables (distributions, outliers, correlations, group totals) with optional LLM interpretation, `{{placeholder}}` templating, titled section merging, and regex match/replace. |
| **Files, System & Integrations (5)** | `FileRead`, `FileWrite`, `SystemWrite`, `Http`, `Notify` | Scoped workspace file I/O (never silently overwrites), user-approved native shell folder export (`.docx`, `.xlsx`, `.pptx`, `.hwpx`, `.pdf`, `.html`, `.rtf`, `.csv`, `.json`, etc.), templated HTTP requests (`{{env:VAR}}` secrets), and Telegram/Discord/WhatsApp dispatches. |
| **Web, Local RAG & Memory (7)** | `WebSearch`, `WebCrawl`, `WebVideo`, `Knowledge`, `KnowledgeAnswer`, `MemoryRead`, `MemoryWrite` | Multi-engine web search as a step of its own, `robots.txt`-compliant web crawling, videos of the web to watch and ask about, local hybrid RAG retrieval & cited Q&A over your document folders, and persistent cross-run canvas memory (`key`, `+key`, `*`, `?query`). |

**On a `Normal` card:**

- **+ Insert a phrase** puts one of 18 ready sentences at the head of the prompt: summary, key points, table, keywords, titles; translation, polishing, plain words; ideas, critique, questions, plan, pros and cons; e-mail, social posts; explaining and writing code. The same menu keeps the prompt as a preset of your own and puts it in again.
- **Web search** is *When needed*, *Always* or *Off* ([how it works](#automatic-web-search)).

**Cards made earlier** in one of the modes that left the list (`Summarize`, `TranslateEn`, `Email`, `WebAnswer`, `AiSearch` and the like) run as they did. **Change to Normal** on such a card makes a plain one that asks for the same thing.

---

## 🤖 4. Supported AI Providers

| Provider | Protocol / Endpoint | Highlights |
|---|---|---|
| **Claude (Anthropic)** | `https://api.anthropic.com/v1/messages` | Streaming, native tool use, thinking budget recovery, native PDF vision, built-in web search (`AiSearch`), Message Batches API, and Claude sandbox skills (`pptx`/`xlsx`/`docx`/`pdf` + uploaded skills). |
| **OpenAI** | `https://api.openai.com/v1/responses` | Responses API, structured outputs, embeddings for Knowledge Bases, vision attachments. |
| **Gemini (Google)** | `generativelanguage.googleapis.com` (`generateContent`) | Streaming SSE, native tool calling, Google Search grounding (`AiSearch`), batch embeddings (`batchEmbedContents`). |
| **DeepSeek** | `https://api.deepseek.com/chat/completions` | Chat/reasoning models, native tool calling, and DeepSeek web search API integration. |
| **Meta Muse API** | `https://api.meta.ai/v1/chat/completions` | OpenAI-compatible chat completions & Llama ecosystem endpoints. |
| **Gnani.ai (Vachana)** | `https://api.vachana.ai/v1/chat/completions` | Evon language model (OpenAI-compatible), plus Gnani text to speech and speech to text for Indian languages and English (no Korean). |
| **Local (Ollama)** | `http://127.0.0.1:11434/api/chat` & `/api/embed` | **100% offline, free, keyless** local inference and local RAG embeddings. |
| **Mock** | Built-in deterministic offline engine | Test graph topology, branching, blueprints, and evaluation suites instantly with zero network calls. |

**Speech to text** (`Transcribe` node, **Settings → Model and key**): **RTZR** (Return Zero, the default; Korean), **NAVER CLOVA Speech** (Korean), **OpenAI** (`gpt-transcribe`), **Gemini** (`gemini-transcribe-1`; recordings over 15 minutes with speakers told apart go to the language model), **ElevenLabs** (`scribe_v3`) and **Gnani** (Indian languages and English). OpenAI and Gemini use the key already set for that provider; RTZR takes a client ID and secret, CLOVA Speech its invoke URL and secret key, ElevenLabs its API key. Upload recordings of other people only with their consent: recording or uploading a conversation without it is against the law in many countries.

**Videos of the web** (`WebVideo` node; right-click the canvas → "Add web video here", or paste a link):
- *Watching:* on Windows the video plays in a window of the app through WebView2, which comes with Windows 11 and with Microsoft Edge. It works like a private browser window: nothing is kept. The site's own player is used (YouTube's in its privacy-enhanced mode, after you agree to YouTube's terms once). Dailymotion videos open in your browser: its terms leave no room for its page inside another program. On macOS and Linux the video opens in your browser.
- *Asking:* write the question in the video node itself, or press **+ Ask** to link prompt nodes, each with its own AI and question. What an AI gets depends on what it can take:

  | AI | A video file (`.mp4`…, or a page with one) | YouTube |
  |---|---|---|
  | **Gemini** | The video itself (up to 500 MB), deleted from its Files API after the answer | The public link itself |
  | **Claude, OpenAI, Meta, DeepSeek Flash, Ollama models that take pictures** | Up to 32 pictures of its scenes and its speech written down with times (Windows takes both out of the file on this PC; on macOS and Linux it gets a record that Gemini writes, or the transcript you pasted) | The transcript you pasted, or a record of the video that Gemini writes for them |
  | **Models that read text only** | The speech written down, or Gemini's record | The same |

  Writing down the speech needs a speech-to-text key; Gemini's record needs a Gemini key, is kept for an hour for further questions, and its cost is added to the node's. An **Ollama** node sends no sound out of this PC. For Vimeo and pages without a video file, the AI reads the page's title and description only. **TED** does not allow its content to be used with AI, so its talks can only be watched; **Dailymotion** does not allow programs to read its pages, so only a transcript you paste is analyzed. What was not seen or heard is said at the start of the answer, and a node that has nothing to go by stops with a message before anything is spent.
- YouTube videos and subtitles are never downloaded. Use only videos and transcripts you have the rights to or permission for. What a site told of a video (its name and picture) is asked for again or deleted within 30 days. Google lists YouTube links in the Gemini API as a preview feature, for public videos only; long videos use many tokens, so set the part to watch.

**Pictures and voices** (`Image` and `Audio` nodes; models in **Settings → Model and key**): the defaults cost nothing and need no key. Pick an engine on the node to use a paid one, with the key already set for that provider. Its price is shown on the node and counts toward the run's estimate and budget limit.

| Node | Engine | What it does |
| :--- | :--- | :--- |
| `Image` | **Pollinations.ai** (default) | Free, one picture every 45 seconds per network, up to 768 pixels. Several image nodes wait in line. |
| `Image` | **Gemini** (`gemini-nano-banana-3`) or **OpenAI** (`gpt-image-2.6-flare`) | Shape, size up to 4K, transparent background, linked nodes' pictures as references, and changing the card's own picture. |
| `Audio` | **Windows / macOS / eSpeak NG** (default) | Offline voices of the PC. |
| `Audio` | **Gemini** (`gemini-3.8-flash-lite-tts`) | 30 voices with a tone in your words, or a talk of two people from `name: words` lines. Tell listeners that the voice is AI. |
| `Audio` | **ElevenLabs** (`eleven_v4`) | The voices of your ElevenLabs account, one for each node if you like, or a talk of two people from `name: words` lines. Its key and voices are in **Settings → Model and key → ElevenLabs**. Tell listeners that the voice is AI. |
| `Audio` | **Gnani** | Indian languages and English. |

A paid request whose answer was lost is not sent again by itself, since it may have been billed.

**Services your text is sent to:** Nothing leaves your PC until a node or a feature that uses an outside service runs.
- **AI providers, speech engines and search APIs** get the prompts, attachments, recordings or searches you run with them, under your own key and their terms.
- **Pollinations.ai** makes the pictures of `Image` nodes that use the free engine: the first 500 characters of the prompt and its inputs go to it, with a request to keep them out of its public feed. Leave personal or secret information out, and check the service's terms and its models' licenses before using a picture commercially.
- **DuckDuckGo** gets the searches when no search API is chosen. It has no official API: its results page is read, so keep it to light personal use and pick a search API with a key for work or many searches.
- **Gemini on a free-tier key:** Google may use what you send to improve its products, and people may read it. Leave personal or secret information out.
- **The AI assistant** sends your message to the AI picked in its window, with the list of nodes, the texts of the nodes it is about and, unless you switch that off, their latest results. Results made by Ollama on your PC are not sent to another company's AI. The line under the input says what goes where.
- **An agent's MCP tools** that delete or change things are off until you allow them, and then it asks you before each call; you can choose "Use freely", "Ask first" or "Do not use" for every tool. An MCP server started on your PC does not get the API keys in your environment variables unless you pick them for it (a key its own arguments name is passed).
- **GitHub** is asked for the newest version number only when you press **Check for a new version** in **Settings → About**, or once a day if you switch that on there. Nothing about your PC goes with it. On Windows, **Get and apply new versions automatically** (off at first) also fetches the new version from this project's releases, checks its SHA-256 against the one GitHub gives, and puts it in place as you close the app; on macOS and Linux the download page is opened.
- **Your own mail** carries what you write under **Settings → About → Send feedback to the developer**: the app only opens a draft with your words, the app version and the name of the operating system.
- Answers grounded with **Google Search** (Gemini) carry Google's Search suggestions, which must stay with the answer where you show it. Results from the **Brave Search API** are not cached; its terms do not allow storing them or training AI models on them, so use another search for results that you keep in a canvas.
- **Serper** is not affiliated with Google. It collects Google's search results; the rights in what is found belong to those sites.
- **ElevenLabs:** voices made on its free plan may not be used commercially.
- The text of the web pages that an AI analysis or report read is dropped once the answer is written. Only the titles and addresses of its sources are saved with the canvas.
- AI analysis begins anew each time: starting the app or running everything by hand clears the answers before it, and no record of them is kept. Pinned answers stay until **New**. A canvas exported for sharing carries no passages of your documents or memory.

---

## 🚀 5. Getting Started

### Option A — Build & Run from Source (Recommended)
1. Install the latest stable **Rust toolchain** (Rust 2024 edition supported): [https://www.rust-lang.org/tools/install](https://www.rust-lang.org/tools/install)
2. Clone and run in release mode:

```powershell
git clone https://github.com/lightgo-la/Symphony-Canvas.git
cd Symphony-Canvas
cargo run --release
```

### Option B — Prebuilt Release for Windows
Download `SymphonyCanvas-v0.10.0-windows-x64.zip` (Intel/AMD) or `SymphonyCanvas-v0.10.0-windows-arm64.zip` (Arm, such as Snapdragon) from [**GitHub Releases**](https://github.com/lightgo-la/Symphony-Canvas/releases), unzip it and run `SymphonyCanvas.exe` (Windows 10/11, 64-bit; nothing to install). The exe is not code-signed, so Windows SmartScreen may warn about an unknown publisher on first start; compare the zip's SHA-256 with the one in the release notes before running it.

Releases after v0.3.0 also have a setup program (`SymphonyCanvas-v<version>-windows-x64-setup.exe` or `-arm64-setup.exe`). It installs for your account only (no administrator rights), adds a Start menu entry and can be removed from **Settings → Apps**. Your canvases, settings and saved keys in `%APPDATA%\PromptCanvas` stay where they are when you install, update or remove it. It is not code-signed either.

### Option C — Prebuilt Release for macOS
Download `SymphonyCanvas-v0.10.0-macos-universal.dmg` from [**GitHub Releases**](https://github.com/lightgo-la/Symphony-Canvas/releases), open it and drag **Symphony Canvas** to **Applications** (macOS 11 or later, Apple silicon and Intel).

The app is **not notarized by Apple**, so macOS blocks its first start. Compare the SHA-256 with the one in the release notes (`shasum -a 256 <file>`), then try to open the app once and choose **System Settings → Privacy & Security → Open Anyway**. On macOS 14 and earlier, Control-click the app and choose **Open**.

- Shortcuts written as `Ctrl` also work with `⌘`.
- The first time you save a key, macOS keeps its encryption key in your login Keychain. After an update it may ask for permission again: if you deny it, the saved keys are not read and have to be entered again.
- `npx`, `uvx` and Python are found in the usual places (Homebrew, `/usr/local/bin`, `~/.local/bin`, …). For others, such as `nvm`, give the MCP server the full path of its command.
- PDF export needs Edge, Chrome, Brave or Chromium in **Applications**.

### Option D — Prebuilt Release for Linux
For 64-bit Intel/AMD PCs. Download the package for your system from [**GitHub Releases**](https://github.com/lightgo-la/Symphony-Canvas/releases), compare its SHA-256 with the one in the release notes (`sha256sum <file>`) and install it; the package manager brings in the Korean font and the libraries it needs.

| System | File | Install | Remove |
|---|---|---|---|
| Ubuntu 22.04 or later | `SymphonyCanvas-v0.10.0-ubuntu-amd64.deb` | `sudo apt install ./SymphonyCanvas-v0.10.0-ubuntu-amd64.deb` | `sudo apt remove symphony-canvas` |
| RHEL 9 or later (Rocky Linux, AlmaLinux) | `SymphonyCanvas-v0.10.0-rhel-x86_64.rpm` | `sudo dnf install ./SymphonyCanvas-v0.10.0-rhel-x86_64.rpm` | `sudo dnf remove symphony-canvas` |
| Fedora 44 or later | `SymphonyCanvas-v0.10.0-fedora-x86_64.rpm` | `sudo dnf install ./SymphonyCanvas-v0.10.0-fedora-x86_64.rpm` | `sudo dnf remove symphony-canvas` |
| Alpine Linux 3.22 or later | `SymphonyCanvas-v0.10.0-alpine-x86_64.apk` | `sudo apk add --allow-untrusted ./SymphonyCanvas-v0.10.0-alpine-x86_64.apk` | `sudo apk del symphony-canvas` |
| Arch Linux | `SymphonyCanvas-v0.10.0-arch-x86_64.pkg.tar.zst` | `sudo pacman -U ./SymphonyCanvas-v0.10.0-arch-x86_64.pkg.tar.zst` | `sudo pacman -R symphony-canvas` |

Start **Symphony Canvas** from the app menu or with `symphony-canvas`.

- The Alpine package is not signed with a key apk knows, hence `--allow-untrusted`: check its SHA-256 first.
- Saved keys are encrypted with a key in your keyring (GNOME Keyring, KWallet). With automatic login the keyring asks for its password: if you close that window, the saved keys are not read and have to be entered again. Without a keyring, keys last for the running app only. On Arch, install `gnome-keyring` (or another Secret Service) yourself.
- Audio nodes speak with eSpeak NG, installed with the package on Ubuntu, RHEL, Fedora and Alpine; on Arch, `sudo pacman -S espeak-ng`.
- `npx`, `uvx` and Python are found in the usual places (`/usr/local/bin`, `~/.local/bin`, `~/.cargo/bin`, …). For others, such as `nvm`, give the MCP server the full path of its command.
- PDF export needs Edge, Chrome, Brave or Chromium: `sudo snap install chromium` (Ubuntu), `sudo dnf install chromium` (Fedora; on RHEL with [EPEL](https://docs.fedoraproject.org/en-US/epel/)), `sudo apk add chromium` (Alpine), `sudo pacman -S chromium` (Arch).

When passing the package on, keep `LICENSE`, `NOTICE`, and `THIRD_PARTY_NOTICES.txt` alongside the executable (third-party notices are also embedded directly in **About → Third-Party Notices**).

> **Note on cloud-synced folders:** if you clone into OneDrive or a similar synced folder, set `CARGO_TARGET_DIR` to a local path outside it to avoid file locking and slow builds.

### First-Run Provider Setup
Without a key the app starts in the demo: the sample plans run at once on the built-in **Mock** provider, which shows how a flow works but does not answer for real. **Connect an AI** on the run page leads to the settings.

1. Open **Settings (`Ctrl+,`) → Model and key** and pick your preferred provider:
   - **Zero-Key Offline Exploration:** Choose **Mock** (instant simulation) or **Local (Ollama)** if Ollama is running locally.
   - **Cloud Providers:** Select **Claude**, **OpenAI**, **Gemini**, **DeepSeek**, **Meta**, or **Gnani**, then enter a **Session Key** (kept in RAM only) or toggle **Remember key on this PC** (encrypted for your OS user), or set the standard environment variable (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `DEEPSEEK_API_KEY`, `MODEL_API_KEY`, `GNANI_API_KEY`).
   - **ElevenLabs** (voices and speech to text) has its own box lower on the same page; its environment variable is `ELEVENLABS_API_KEY`. A run that needs a key you have not set does not start and opens the box for it.
2. Click **Test connection** to verify your model and endpoint.
3. *(Optional)* Assign different providers/models to individual nodes from the node card or the right-side **Inspector** panel.

### Building with the AI Assistant
Press the round button at the bottom right of the canvas or `Ctrl+J`, and write what you want in your own words, in any language.

| You say | What happens |
|---|---|
| "Build a flow that researches a topic and writes it up as a report" | It adds the nodes with complete prompts and links them. |
| "Make 40 cards, one for each chapter" | It has them made as a plan, ten at a time and with no limit on the count, and opens it in **Samples & library**: change or leave out nodes, then add them. |
| "Have this node answer as a table" (with a node selected) | It changes that node's prompt and shows the lines that changed. |
| "Find out why nodes failed and fix them" | It reads the errors and results and fixes what the canvas can fix. |
| "Set `client` to ACME and run it" | It sets the run variable and offers a run button with the number of nodes and the expected cost. |
| "Put these prices in a table" / "Correct the memo" | It makes notes and tables on the canvas and rewrites one it has read in full. |
| "Switch to a dark theme" / "Where do I add an MCP server?" | It changes the setting or opens the page. |

- **Every answer lists what it changed.** **Undo** under the answer takes all of it back in one step, and `Ctrl+Z` works as always.
- **Changes are made right away.** Switch **Apply changes right away** off (gear in the window) to see the list first. An answer that read text from the web or a tool, and any answer about a canvas that came from somebody else, always shows the list first.
- **To look at new nodes one by one**, press **Plan preview** on such a list: they open as a plan in which you change or leave out nodes before you add them.
- **Deleting always asks.** So does a run; **Start runs without asking** skips the question for runs that do not save files, send anything or run code.
- **A text only you have** (a mail, a report) gets a box under the answer. Paste it there and it goes into every prompt that waits for it. Two texts to compare, such as a job post and a résumé, get a box each. A run started while a text is still missing waits and brings you to its box; press **Run** once more to go on without it.
- **The run button** runs what the answer added or changed, with the nodes that read it. **Run and check the results** also sends the results back to the assistant when the run ends, so that it can fix what went wrong.
- **A window of its own:** the button at the top moves the conversation out of the canvas into a window that stays above other programs, so you can talk while you read a document or a web page.
- **Which AI answers** is picked at the top and does not change the AI your nodes use. With **Ollama** the canvas never leaves your PC. The amount this conversation has cost is shown under the input.
- The conversation belongs to the document and is kept on your PC only, never in the canvas file you share. Models make mistakes: read the prompts it writes before a costly run.

### The Desktop Widget
Press `F9` (or **View → Desktop widget** in the left menu). A small window opens at the top right of the screen and stays above other programs.

- **Quick question:** type and press `Enter` or `Ctrl+Enter` (`Shift+Enter` for a new line). `Ctrl+Enter` works anywhere in the widget, with the cursor out of the box too. The answer streams in below, with its cost, and can be copied or put on the canvas as a node. The AI is picked at the top and does not change the AI your nodes use.
- **From any program (Windows):** `Alt+Shift+Space` opens the widget, brings it up, or closes it when you are in it. Text or a picture you copied since the last time is attached to the question box. Nothing is sent until you run it, `×` takes it out, and what a password manager marks as private is not taken. The gear at the top picks another key or none, and turns the copied part off. If another program has the key, the settings there say so.
- **One press:** Summarize, Translate, Polish and Explain simply are asked at once about what is in the box or attached, or else about the answer on show. The arrow after them has every ready sentence and your own presets. Translate goes into the language of the app; Korean text goes into English when the app is in Korean.
- **Pictures and files:** paste a screenshot with `Ctrl+V`, drop files on the widget, or press `＋`.
- **Follow-up questions:** a question goes on from the last six of the same conversation, which are sent with it (and cost tokens). The page icon at the right starts a new conversation, and so does an hour without a question. What an AI on your PC was asked is not sent along to a company's AI.
- **Past questions:** the last 100 questions and answers are kept on this PC for the next start; press the count between the arrows for the list. Attached text, pictures and files are not stored, only their names. The gear turns this off, which deletes the file, or clears the list.
- **A run of the canvas:** while all or selected nodes run, the widget shows how many are done, failed or waiting for approval, with a stop button. When the run ends, or a node waits for approval, and you are not looking at the app, a Windows notification says so.
- **A node of the canvas:** pick it at the top left. Its prompt is shown and can be changed (`Ctrl+Z` on the canvas takes that back), and `Enter` or `Ctrl+Enter` runs it. The result, picture and cost appear in the widget. A node that waits for approval says so; approve it on the canvas.
- **The buttons at the top** keep the widget above other windows or not, put the main window away or bring it back, and close the widget. Drag the top row to move it, its edges to resize it; its place, size and AI are kept for the next start.
- The widget is a part of the app: closing the main window closes it too. Minimize the main window to keep only the widget.

### Automatic Web Search
Pick a search API with a key in **Settings → Web and files** (Tavily, Brave, Serper, or DeepSeek with its AI key). From then on a node or a widget question that needs current facts is searched without picking a mode for it.

A `Normal` card has its own choice, **Web search**:

| Choice | What it does |
|---|---|
| **When needed** | The AI asks for a search when it needs one. Works once a search API with a key is set up. |
| **Always** | The web is searched before every answer. Works without a search key: first the search API with a key, else the own search of Claude or Gemini, else DuckDuckGo. When the search fails, the node fails instead of answering from memory. |
| **Off** | The web is never searched. |

For **When needed**:

- **Who decides:** the AI that answers. It is told today's date and may ask for up to two searches in place of an answer. The app then searches, reads up to three pages and asks it once more, so a searched answer is two AI calls and an answer without a search is one. (With **Always**, a short question that stands alone is searched for as it is and takes one call.)
- **Where it works:** in the widget, and in `Normal` cards, inside sub-canvases too. Repeat, agents and discount runs do not search, nor do earlier cards of modes that only work on the text they are given (Summarize, Translate, Polish, Title…).
- **What goes out:** only the search words, to the search service you picked. E-mail addresses, phone numbers and keys are taken out of them. This holds for **Ollama** too: with the switch on, the search words of a local model leave your PC.
- **What comes back** counts as outside text: a step after it that sends something or runs code asks you first.
- Turn it off with **Search the web by itself when an answer needs current facts**. Blocked domains of the AI analysis are never used here either.

---

## ⌨️ 6. Essential Keyboard Shortcuts

Press **`F1`** anytime in the app to open the complete shortcut reference, where every command's keys can be changed.

| Shortcut | Action |
|---|---|
| `Ctrl+Enter` or `F5` / `Shift+Enter` or `F6` | Run all enabled (`ON`) nodes / Run selected nodes (`F5` and `F6` work while you type in a prompt too) |
| `Ctrl+J` | Open or close the AI assistant |
| `F9` / `Alt+Shift+Space` | Open or close the desktop widget / the same from any program (Windows) |
| `Ctrl+K` / `Space` / `G` | Command palette / Leader-key panel / Letters on the cards to jump to one |
| `S` or `F7` / `I` / `O` | Show the selection as prompt only / picture card / bare image (press again for the whole card) |
| `Esc ×2` or `Shift+Esc` | Cancel all active worker runs |
| `Ctrl+N` / `Ctrl+D` / `Delete ×2` | Add new node (it starts as prompt only; the switch is on the node page of the left menu) / Duplicate selection / Two-step safe delete (nodes, or a table, memo, text or picture picked by its top bar; `Esc` steps out of the words or cells to the note) |
| `L` / `Ctrl+G` | Chain-link selected nodes in order / Group selected nodes |
| `F2` / `F8` | Rename selected node / Jump to next failed node |
| `F` / `Ctrl+0` / `Ctrl+Wheel` | Fit selection (or whole canvas) / Reset zoom to 100% / Smooth cursor-anchored zoom |
| `Ctrl+F` / `Ctrl+R` / `Ctrl+,` | Search nodes, notes & table cells / Toggle Live Results panel / Open Settings |
| `Ctrl+S` / `Ctrl+Shift+S` / `Ctrl+O` | Save / Save As / Open canvas JSON |
| `Ctrl+Z` / `Ctrl+Y` | Undo / Redo (nodes, links, layout, sticky notes, formatting) |

---

## 📁 7. Project Structure (135 Modules)

```text
src/
├── main.rs          App entry point, window icon, child-process `--pdf-text` dispatch, crash log
├── instance.rs      One running copy per save file (named mutex on Windows, file lock elsewhere)
├── newer.rs         Whether a newer version was released (asked only when you want it)
├── selfupdate.rs   Taking a new version in as the app closes (Windows, off at first)
├── recent.rs        Recent files, recovery copies, missed scheduled runs, files opened from outside
├── shellreg.rs      The `.symphony` file type and the start with Windows (per user, off at first)
├── bundle.rs        A canvas with its pictures, sounds and attachments as one `.zip`
├── closing.rs      Saves as the app or Windows ends, and what the next start makes of a crash
├── winkeep.rs       The window's size and place from one start to the next
├── app.rs           Frame update loop (background logic + UI pass), shortcuts, save hooks
├── frame.rs         One frame's UI pass: the panels, the canvas and the windows over it
├── state.rs         Application state, undo/redo stack, modal/overlay management
├── node.rs          Pure graph model, the node modes, cycle detection, topological sort
├── modes.rs         What running each node mode does: one table that every rule reads
├── phrases.rs       Ready sentences for a prompt, and earlier modes turned into plain cards
├── cards.rs         Immediate-mode canvas, node cards, ports, links, groups, minimap
├── cardparts.rs     The parts of a card's body
├── picked.rs       Notes, tables and pictures picked, moved, copied and deleted together with nodes
├── nodeopts.rs      A node's options, drawn the same on the card and in the inspector
├── assist.rs        AI assistant: what the model is told, and its changes checked & applied
├── assistui.rs      The assistant's button, conversation widget and window
├── autoweb.rs       The web searched by itself when an answer needs it
├── tables.rs        Table notes: rows & columns, picked cells, joins, sort & filter, totals, files
├── tableview.rs     A table note on the canvas: its cells drawn, picked & typed in, edges, menu
├── notelink.rs      Notes linked into nodes: tables, texts & pictures sent with the prompt
├── canvasimage.rs   Pictures on the canvas, kept as the app's own copies named by content
├── canvasshot.rs    The canvas saved as one picture, drawn without its overlays
├── menupage.rs      Left icon rail & feature pages (run, file, node, view, settings)
├── rightpage.rs     Right icon rail & pages (results, selected node, AI analysis, share)
├── aside.rs        Threads for work beside the window, told when the PC has no room for one
├── gui.rs           Shared painted icons, cards, tiles, rows & the feature-window shell
├── winreg.rs        Registry of every feature window (kind, Esc rule, open & close)
├── editwin.rs       The window an answer is corrected in (text, tables, files, AI)
├── writeon.rs       Gets the rest of an answer cut off at the output limit
├── inspector.rs     Right-panel selected-node editor & shared option controls
├── panels.rs        Settings, About, Third-Party Notices viewer, samples & plans, tool modals
├── run.rs           Multi-threaded job execution (LLM, Agent, MCP, Python, Web, RAG)
├── runctl.rs        Retries, fingerprint reuse cache, run history/resume, file watcher
├── retry.rs        Which errors a call is tried again after, and how long it waits
├── runui.rs         Run variables, run history, budget/policy & interrupted-run dialogs
├── sched.rs         Pure concurrency-bounded DAG execution state machine
├── flow.rs          Calls & spending counted for a canvas and its sub-canvases together
├── ahead.rs         Before a run: missing keys and what its paid calls will take
├── shape.rs        A number or JSON asked for alone, kept without what is around it
├── aimark.rs        "AI-generated" in the properties of files an AI made
├── schedule.rs      One-time, daily, and interval batch/per-node schedulers
├── llm.rs           Unified client for Mock, Claude, OpenAI, Gemini, DeepSeek, Meta, Gnani, Ollama
├── gnani.rs         Gnani.ai: Evon chat, text to speech, and speech to text (REST & batch)
├── eleven.rs        ElevenLabs: the account's voices, reading aloud & speech to text
├── speech.rs        Shared speech settings, request pacing, multipart uploads & WAV handling
├── transcribe.rs    Speech-to-text node over RTZR, CLOVA Speech, OpenAI, Gemini, ElevenLabs & Gnani
├── filmsound.rs    The sound of a video, taken out on this PC for speech to text (Windows)
├── voice.rs         Audio nodes read by Gemini or ElevenLabs, in one voice or as a talk of two
├── speech_ui.rs     Speech and picture settings and node controls
├── pricing.rs       Dated token pricing table (USD / 1M tokens) for transparent estimates
├── modelpick.rs    Models installed in Ollama to pick from, and prices typed in by hand
├── estimate.rs      Pre-run token & cost estimator across linked chains and maps
├── agent.rs         Autonomous multi-turn tool-calling agent loop (native & JSON modes)
├── mcp.rs           MCP client (stdio & Streamable HTTP; 2026-07-28 stateless & legacy)
├── mcpserve.rs      Built-in 127.0.0.1 Bearer-authenticated MCP server & `/hook` trigger
├── mcpwire.rs       Shared MCP 2026-07-28 stateless `_meta` and header encoding wire rules
├── askui.rs         Interactive user-elicitation dialogs requested by MCP servers
├── skills.rs        Agent Skills (`SKILL.md`) parser, SHA-256 manifest verifier & rules
├── skillapp.rs      Skill discovery, approvals, A/B benchmarking, drafting & Claude upload
├── samples.rs       Plans that ship with the app
├── assistnotes.rs  The notes and tables the assistant reads, makes and rewrites
├── blueprint.rs     Natural-language-to-DAG planner, multi-part generator & auto-repair
├── subcanvas.rs     Nested saved-canvas execution engine
├── knowledge.rs     Local document chunker, embedder & hybrid semantic+lexical index
├── kbapp.rs         Background Knowledge Base builder, cost check & node integration
├── memory.rs        Persistent cross-run key-value Canvas Memory (`remember` / `recall`)
├── http.rs         Shared blocking HTTP client cache (one per timeout)
├── deskwidget.rs    The desktop widget: a question or a node, run in a small window
├── widgettalk.rs    What a widget question takes along, ready questions & the kept ones
├── hotkey.rs        The key that opens the widget from any program, & what was copied (Windows)
├── toast.rs         Windows notifications for a run that ended or a node that waits
├── filmframes.rs    Pictures of a video file's scenes
├── videowatch.rs    What a video becomes for an AI that cannot watch it: speech, a record
├── webvideo.rs      Links to web videos: what their sites say, how they play, what the model gets
├── webvideo_ui.rs   The video on its card and in its window
├── player.rs        The WebView2 a video plays in (Windows)
├── web.rs           Search APIs (Brave, Tavily, Serper, DeepSeek, DDG) & SSRF-safe crawler
├── liveai.rs        Grounded AI over live outputs (Fact Check, Dual-AI, Report, Diagnosis)
├── liveground.rs    Source policies, domain caps, claim extraction & deterministic checks
├── liveparts.rs    Results too long for one call, read in parts
├── factcheck.rs     A fact check's verdicts: quotes held against the sources, counts, table
├── figures.rs       Totals, shares, changes and date order of a result, recalculated by the app
├── charts.rs        Bar & line charts of a report, drawn only from numbers the app finds in the text
├── review.rs        A report read again by an AI and put right, each point checked by the app
├── research.rs      One more search for the figures a decision rests on
├── checked.rs       What a judge is given to grade by, and what a card says of its answer
├── evals.rs         Dataset-driven Evaluation Suites: deterministic checks & grading by AI
├── versions.rs      Run-semantic canvas snapshots & structural diff engine
├── suiteapp.rs      UI & runner for Evaluation Suites and Canvas Version History
├── dataprof.rs      Local tabular statistics profiler (CSV, TSV, XLSX, JSON, Markdown)
├── exec.rs          Pure text/data flow engines (Extract, Template, Merge, Regex, Judge)
├── attach.rs        Node file attachments (Office, HWPX, code, vision images, PDFs)
├── photo.rs        Pictures turned upright and made small enough to send, iPhone HEIC included
├── pdftext.rs       Fault-isolated child-process PDF text extractor
├── formfill.rs      Company Word & Excel forms filled in: placeholders, lists, tables
├── formsheet.rs     Excel forms: rows put in, references moved, formats & headers
├── sheetcalc.rs     Excel formulas moved and worked out for the filled forms
├── formcheck.rs     A form's placeholders shown & checked before a run
├── officeread.rs    Word, PowerPoint & Hanword read as text with their tables
├── filegen.rs       Native DOCX, XLSX, PPTX, HWPX, PDF, HTML, RTF, CSV/TSV/JSON generator
├── reportdesign.rs  Customizable visual themes & typography for exported AI reports
├── reportview.rs    Structured table renderer & document exporter for Live AI reports
├── sysout.rs        User-approved system folder writer (OneDrive/KnownFolder aware)
├── media.rs         Offline speech synthesis (Windows, macOS, Linux) & saved media files
├── picture.rs       Image nodes: Pollinations.ai, Gemini and OpenAI
├── nodeimage.rs     Off-thread image decoding & GPU texture upload cache
├── mdtext.rs        Markdown drawn on the canvas for text boxes and memos
├── tabledata.rs     Canvas tables of any size, shared until changed
├── tidy.rs          Finds made pictures & sounds nothing uses, for the recycle bin
├── alarm.rs         Non-blocking Telegram, Discord & WhatsApp completion notifications
├── share.rs         Email, social, messenger & clipboard sharing helpers
├── commands.rs      Every keyboard command: keys, leader sequences, search & user key map
├── keyui.rs         Command palette, leader panel, card letters & shortcut editor
├── resultimage.rs   Results rendered to one PNG picture
├── symbols.rs       Symbol badge of every node kind, and the ones to pick from
├── otel.rs          OpenTelemetry GenAI semantic-convention OTLP/HTTP span exporter
├── secret.rs        Per-user credential encryption (Windows DPAPI, macOS Keychain, Linux keyring)
├── store.rs         JSON autosave/restore & credential-stripped sharing export
├── proctree.rs      Child-process tree lifecycle (Windows Job Objects, process groups)
├── filedialog.rs    Non-blocking threaded native file/folder dialogs
├── fonts.rs         Per-language system font chains & glyph coverage tests for every language
├── memofont.rs      Async installed-font catalog & rich per-note/memo text styling
├── copytext.rs      Universal right-click copy & text-field context menus
├── theme.rs         54 built-in themes & WCAG contrast helpers
├── gradient.rs      The 20 gradient designs: rails, canvas, title bars, buttons, icon plates
├── i18n.rs          Korean-keyed UI dictionary, 34 languages (`src/locales/*.json`) & key verifier
├── zoom.rs          Cursor-anchored wheel-zoom & marquee selection math
├── usability.rs     20,000-scenario randomized graph, table & state invariant test suites
├── qc.rs            40,000-case randomized QC suites (blueprints, placements, UI frames, notes & tables)
└── teststubs.rs     Headless stand-ins for file dialogs & browser launches during tests
```

---

## 🛠️ 8. Development & Quality Assurance

Symphony Canvas enforces strict zero-warning static analysis, complete translation key coverage in all 34 languages, Windows, macOS and Ubuntu font glyph coverage, and **2,739 automated tests** (including **60,000 randomized property/QC scenarios** across `usability.rs` and `qc.rs`):

```powershell
cargo c                                  # Fast typecheck across all targets (alias)
cargo t                                  # Full test suite (2,739 unit + usability + QC tests)
cargo t -- qc_                           # Run 40k randomized QC suites only
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo run --profile fast                 # Release-optimized build without LTO for profiling
```

On a Windows PC with Microsoft Office, `powershell -File packaging/windows/check_office.ps1` fills forms made by Excel and Word, opens the results in the real programs and compares every kept total with Excel's own.

`packaging/windows/setup.iss` builds the Windows setup program with [Inno Setup 6](https://jrsoftware.org/isinfo.php), and `packaging/windows/check_setup.ps1` installs it into a temporary folder, checks the files, the Start menu entry and the version, and removes it again with what the app told Windows (the file type and the start with Windows). The release workflow runs both.

---

## 📄 9. License & Notices

Copyright © 2026 yhlee.

Distributed under the **Apache License, Version 2.0**. See [LICENSE](LICENSE) and [NOTICE](NOTICE) for full terms.

Third-party open-source Rust crate notices, dual-license elections, `MPL-2.0` source pointers, and embedded font licenses (`SIL Open Font License 1.1`, `Ubuntu Font Licence 1.0`, `MIT / Bitstream Vera`) are provided in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt) and built directly into the application under **About → Third-Party Notices** (`정보 → 오픈소스 라이선스 고지`).

The app icon (the letter S with a treble clef) was generated with AI.

**Use and privacy:** what to know about copyright, the video sites' terms, AI-generated results, recordings and personal data is in [src/legal/en.md](src/legal/en.md) and [src/legal/ko.md](src/legal/ko.md), and in the app under **About → Use and privacy** (`정보 → 이용 안내와 개인정보`). Texts an AI wrote that are saved as Word, Excel, PowerPoint, Hanword, PDF, HTML or RTF, and pictures and voices an AI made, carry the mark `AI-generated` in their file properties. This is information, not legal advice.

This product was developed with reference to Hancom's published documentation of the HWP document file (.hwp). (본 제품은 한컴의 HWP 문서 파일(.hwp) 공개 문서를 참고하여 개발하였습니다.)

*Trademark Notice: All third-party product names, logos, and brands (including Claude, Anthropic, OpenAI, Gemini, Google, DeepSeek, Meta, Llama, Ollama, Gnani.ai, Vachana, Evon, ElevenLabs, NAVER, CLOVA, RTZR, Return Zero, Pollinations.ai, Brave, Tavily, Serper, DuckDuckGo, Microsoft, Windows, Word, Excel, PowerPoint, Apple, macOS, Linux, Ubuntu, Python, GitHub, Hancom, Hanword, YouTube, Vimeo, Dailymotion, TED, Telegram, Discord, WhatsApp, X, LinkedIn, Facebook, Instagram, and Threads) are property of their respective owners and are used solely to indicate interoperability. Symphony Canvas is an independent project and is not affiliated with, endorsed by, or sponsored by any of these organizations.*
