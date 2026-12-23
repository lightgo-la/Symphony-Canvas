//! Plans that ship with the app. Each comes in Korean and in English (other screens take
//! the English one), and starts from an example input, so it runs as soon as it is added: on the offline demo provider the flow is real
//! and the text is demo text. They load without a model, through the blueprint preview.
//!
//! None of them writes a file, calls a web hook or sends a message: a plan that acts on the
//! world puts a person's approval before it.

use crate::i18n::Lang;

/// What a plan needs before it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ready {
    /// Runs as added.
    Now,
    /// Searches the web.
    Internet,
}

impl Ready {
    /// The label (an i18n key).
    pub(crate) fn label(self) -> &'static str {
        match self {
            Ready::Now => "바로 실행",
            Ready::Internet => "인터넷 필요",
        }
    }
}

/// One plan that ships with the app.
pub(crate) struct Builtin {
    /// Its name in the library (an i18n key).
    pub(crate) name: &'static str,
    /// One line on what it does (an i18n key).
    pub(crate) about: &'static str,
    pub(crate) ready: Ready,
    /// What it shows of the app (i18n keys).
    pub(crate) tags: &'static [&'static str],
    ko: &'static str,
    en: &'static str,
}

impl Builtin {
    /// The plan JSON in the screen's language: Korean for Korean, English for the rest.
    pub(crate) fn json(&self, lang: Lang) -> &'static str {
        if lang == Lang::Ko { self.ko } else { self.en }
    }
}

pub(crate) const BUILTIN: &[Builtin] = &[
    Builtin {
        name: "기사 요약 → 번역 → 검수",
        about: "예시 기사를 요약하고 번역한 뒤 번역을 검수합니다",
        ready: Ready::Now,
        tags: &["단계 잇기"],
        ko: r#"{"title":"기사 요약·번역","nodes":[
{"title":"예시 기사","prompt":"시립도서관이 다음 달부터 평일 운영 시간을 밤 10시까지 늘린다. 도서관은 지난해 이용자 설문에서 응답자의 62%가 퇴근 뒤에는 이용하기 어렵다고 답한 데 따른 조치라고 밝혔다. 늘어난 시간에는 열람실과 자료실만 열고, 문화 강좌는 지금처럼 저녁 7시에 마친다. 도서관은 석 달 동안 이용자 수를 지켜본 뒤 주말 연장도 검토할 계획이다.","mode":"template","inputs":[],"memo":"예시 기사입니다. 실제 기사로 바꾸세요"},
{"title":"요약","prompt":"기사의 핵심을 3줄로 요약하세요.","mode":"summarize","inputs":[0],"memo":"기사의 핵심을 3줄로 줄입니다"},
{"title":"영어 번역","prompt":"요약을 자연스러운 영어로 번역하세요.","mode":"translate_en","inputs":[1],"memo":"요약을 영어로 옮깁니다"},
{"title":"번역 검수","prompt":"원문 요약과 번역을 비교해 오역과 어색한 표현을 고친 최종 번역만 쓰세요.","mode":"normal","inputs":[1,2],"memo":"오역을 잡고 최종 번역을 냅니다"}]}"#,
        en: r#"{"title":"Article summary and translation","nodes":[
{"title":"Example article","prompt":"The city library will stay open until 10 p.m. on weekdays from next month. The library said the change follows last year's survey, in which 62% of users said they could not come after work. Only the reading rooms and stacks will open in the extra hours; classes will still end at 7 p.m. After three months of watching visitor numbers, the library will consider longer weekend hours too.","mode":"template","inputs":[],"memo":"An example article. Replace it with a real one"},
{"title":"Summary","prompt":"Summarize the article's key points in three lines.","mode":"summarize","inputs":[0],"memo":"Cuts the article to three lines"},
{"title":"Korean translation","prompt":"Translate the summary into natural Korean.","mode":"translate_ko","inputs":[1],"memo":"Puts the summary into Korean"},
{"title":"Translation check","prompt":"Compare the summary with its translation, fix mistranslations and awkward phrasing, and write only the final translation.","mode":"normal","inputs":[1,2],"memo":"Catches mistranslations and gives the final version"}]}"#,
    },
    Builtin {
        name: "웹 조사 → 정리 → 보고서",
        about: "웹에서 근거를 찾아 불릿으로 정리하고 출처를 단 보고서를 씁니다",
        ready: Ready::Internet,
        tags: &["웹 검색"],
        ko: r#"{"title":"웹 조사 보고서","nodes":[
{"title":"웹 조사","prompt":"다음 주제의 최신 정보를 찾아 답하세요: 가정에서 전기 요금을 줄이는 방법","mode":"web_answer","inputs":[],"memo":"웹에서 근거와 함께 찾습니다. 주제를 바꿔 쓰세요"},
{"title":"핵심 정리","prompt":"조사 결과의 핵심을 불릿으로 정리하세요.","mode":"bullets","inputs":[0],"memo":"핵심만 불릿으로 추립니다"},
{"title":"보고서","prompt":"정리한 내용으로 1쪽 분량의 보고서를 쓰세요. 출처를 끝에 다세요.","mode":"normal","inputs":[0,1],"memo":"최종 보고서를 씁니다"}]}"#,
        en: r#"{"title":"Web research report","nodes":[
{"title":"Web research","prompt":"Find the latest information on this topic and answer: ways to cut a household's electricity bill","mode":"web_answer","inputs":[],"memo":"Searches the web and cites sources. Change the topic"},
{"title":"Key points","prompt":"List the key points of the research as bullets.","mode":"bullets","inputs":[0],"memo":"Keeps only the key points"},
{"title":"Report","prompt":"Write a one-page report from the key points. List the sources at the end.","mode":"normal","inputs":[0,1],"memo":"Writes the final report"}]}"#,
    },
    Builtin {
        name: "아이디어 → 장단점 → 실행 계획",
        about: "예시 주제로 아이디어를 넓히고 비교해 실행 계획을 세웁니다",
        ready: Ready::Now,
        tags: &["단계 잇기"],
        ko: r#"{"title":"아이디어 기획","nodes":[
{"title":"주제","prompt":"동네 카페의 평일 오후 손님 늘리기","mode":"template","inputs":[],"memo":"예시 주제입니다. 실제 주제로 바꾸세요"},
{"title":"아이디어","prompt":"주제로 아이디어 5가지를 내세요.","mode":"expand","inputs":[0],"memo":"아이디어를 넓힙니다"},
{"title":"장단점","prompt":"각 아이디어의 장단점을 비교하세요.","mode":"pros_cons","inputs":[1],"memo":"아이디어를 비교합니다"},
{"title":"실행 계획","prompt":"가장 나은 아이디어 하나를 골라 실행 계획을 세우세요.","mode":"plan","inputs":[2],"memo":"고른 안의 계획을 세웁니다"}]}"#,
        en: r#"{"title":"Idea planning","nodes":[
{"title":"Topic","prompt":"Bringing more customers to a neighborhood cafe on weekday afternoons","mode":"template","inputs":[],"memo":"An example topic. Replace it with yours"},
{"title":"Ideas","prompt":"Come up with five ideas on the topic.","mode":"expand","inputs":[0],"memo":"Widens the ideas"},
{"title":"Pros and cons","prompt":"Compare the pros and cons of each idea.","mode":"pros_cons","inputs":[1],"memo":"Compares the ideas"},
{"title":"Action plan","prompt":"Pick the best idea and make an action plan for it.","mode":"plan","inputs":[2],"memo":"Plans the chosen idea"}]}"#,
    },
    Builtin {
        name: "초안 3개 → 평가로 최선 고르기",
        about: "같은 제품의 홍보 문구 세 가지를 써서 평가로 가장 나은 것을 고릅니다",
        ready: Ready::Now,
        tags: &["평가"],
        ko: r#"{"title":"문구 비교","nodes":[
{"title":"제품","prompt":"접이식 무선 충전 거치대 겸 보조배터리. 10,000mAh, 무게 180g, 손바닥만 한 크기.","mode":"template","inputs":[],"memo":"예시 제품입니다. 실제 제품 설명으로 바꾸세요"},
{"title":"초안 A","prompt":"제품의 홍보 문구를 감성적으로 한 문단 쓰세요.","mode":"normal","inputs":[0],"memo":"감성 중심 초안"},
{"title":"초안 B","prompt":"제품의 홍보 문구를 기능 중심으로 한 문단 쓰세요.","mode":"normal","inputs":[0],"memo":"기능 중심 초안"},
{"title":"초안 C","prompt":"제품의 홍보 문구를 짧고 재치 있게 쓰세요.","mode":"normal","inputs":[0],"memo":"짧은 초안"},
{"title":"평가","prompt":"설득력, 간결함, 정확성","mode":"judge","inputs":[1,2,3],"memo":"세 초안 중 최선을 고릅니다"}]}"#,
        en: r#"{"title":"Copy comparison","nodes":[
{"title":"Product","prompt":"A foldable wireless charging stand that is also a power bank. 10,000 mAh, 180 g, the size of a palm.","mode":"template","inputs":[],"memo":"An example product. Replace it with yours"},
{"title":"Draft A","prompt":"Write one paragraph of emotional ad copy for the product.","mode":"normal","inputs":[0],"memo":"Draft built on feeling"},
{"title":"Draft B","prompt":"Write one paragraph of ad copy for the product, built on its features.","mode":"normal","inputs":[0],"memo":"Draft built on features"},
{"title":"Draft C","prompt":"Write short, witty ad copy for the product.","mode":"normal","inputs":[0],"memo":"Short draft"},
{"title":"Judge","prompt":"Persuasiveness, brevity, accuracy","mode":"judge","inputs":[1,2,3],"memo":"Picks the best of the three drafts"}]}"#,
    },
    Builtin {
        name: "이메일 초안 → 다듬기 → 승인",
        about: "용건으로 이메일 초안을 쓰고 다듬은 뒤 사람이 확인하고 넘깁니다",
        ready: Ready::Now,
        tags: &["승인"],
        ko: r#"{"title":"이메일 작성","nodes":[
{"title":"용건","prompt":"받는 사람: 박 팀장님\n용건: 다음 주 화요일 오전 회의를 수요일 오후 2시로 옮기고 싶다. 자료는 화요일까지 보낸다.","mode":"template","inputs":[],"memo":"예시 용건입니다. 실제 받는 사람과 용건으로 바꾸세요"},
{"title":"초안","prompt":"받는 사람과 용건으로 이메일 초안을 쓰세요.","mode":"email","inputs":[0],"memo":"이메일 초안을 씁니다"},
{"title":"다듬기","prompt":"더 정중하고 간결하게 다듬으세요.","mode":"polish","inputs":[1],"memo":"문장을 다듬습니다"},
{"title":"보내기 전 확인","prompt":"보내기 전에 받는 사람과 내용, 숫자를 확인하세요.","mode":"approve","inputs":[2],"memo":"사람이 확인한 뒤 넘깁니다"}]}"#,
        en: r#"{"title":"Email writing","nodes":[
{"title":"Request","prompt":"To: Ms. Park, team lead\nAbout: move next Tuesday's morning meeting to Wednesday at 2 p.m. The documents will be sent by Tuesday.","mode":"template","inputs":[],"memo":"An example request. Replace it with the real recipient and request"},
{"title":"Draft","prompt":"Write an email draft to the recipient about the request.","mode":"email","inputs":[0],"memo":"Writes the email draft"},
{"title":"Polish","prompt":"Make it more polite and concise.","mode":"polish","inputs":[1],"memo":"Polishes the wording"},
{"title":"Check before sending","prompt":"Before sending, check the recipient, the content and the numbers.","mode":"approve","inputs":[2],"memo":"Goes on after a person checks it"}]}"#,
    },
    Builtin {
        name: "문의 분류 → 승인 → 답장",
        about: "받은 문의를 규칙으로 나눠 급한 것만 답장 초안을 쓰고, 보내기 전에 사람이 확인합니다",
        ready: Ready::Now,
        tags: &["분기", "승인"],
        ko: r#"{"title":"문의 처리","nodes":[
{"title":"받은 문의","prompt":"지난주에 주문한 블렌더가 전원이 들어오지 않습니다. 오류 표시등만 깜박입니다. 교환이나 환불을 받고 싶습니다. 주문번호는 A-20391입니다.","mode":"template","inputs":[],"memo":"예시 문의입니다. 실제 문의로 바꾸세요"},
{"title":"분류","prompt":"긴급: /환불|오류|불만/\n일반: *","mode":"branch","inputs":[0],"memo":"환불·오류·불만이 있으면 긴급 가지로 보냅니다"},
{"title":"답장 초안","prompt":"고객에게 사과하고 교환·환불 절차를 안내하는 답장을 쓰세요.","mode":"email","inputs":[1],"branch":"긴급","memo":"긴급 문의에 답장 초안을 씁니다"},
{"title":"보내기 전 확인","prompt":"답장이 약속한 교환·환불과 날짜가 회사 규정에 맞는지 확인하세요.","mode":"approve","inputs":[2],"memo":"사람이 확인한 뒤에 보냅니다"},
{"title":"요약","prompt":"문의 내용을 한 줄로 요약하세요.","mode":"summarize","inputs":[1],"branch":"일반","memo":"일반 문의는 한 줄로 줄여 둡니다"}]}"#,
        en: r#"{"title":"Customer inquiries","nodes":[
{"title":"Inquiry","prompt":"The blender I ordered last week won't power on. Only the error light blinks. I'd like an exchange or a refund. My order number is A-20391.","mode":"template","inputs":[],"memo":"An example inquiry. Replace it with a real one"},
{"title":"Sort","prompt":"urgent: /refund|error|complaint/\nnormal: *","mode":"branch","inputs":[0],"memo":"Sends refunds, errors and complaints down the urgent branch"},
{"title":"Reply draft","prompt":"Write a reply that apologizes to the customer and explains how the exchange or refund works.","mode":"email","inputs":[1],"branch":"urgent","memo":"Drafts a reply to an urgent inquiry"},
{"title":"Check before sending","prompt":"Check that the exchange, refund and dates the reply promises follow company policy.","mode":"approve","inputs":[2],"memo":"Sent only after a person checks it"},
{"title":"Summary","prompt":"Summarize the inquiry in one line.","mode":"summarize","inputs":[1],"branch":"normal","memo":"A normal inquiry is kept as one line"}]}"#,
    },
    Builtin {
        name: "판매 데이터 → 정확한 통계 → 해석",
        about: "표의 합계·평균을 모델 없이 정확히 계산하고, 그 숫자로만 해석합니다",
        ready: Ready::Now,
        tags: &["정확한 계산"],
        ko: r#"{"title":"판매 분석","nodes":[
{"title":"판매 데이터","prompt":"지역,제품,매출,수량\n서울,커피,1200000,400\n부산,커피,800000,270\n서울,차,450000,150\n대구,커피,600000,200\n부산,차,300000,100","mode":"template","inputs":[],"memo":"예시 CSV입니다. 실제 데이터로 바꾸거나 파일을 붙이세요"},
{"title":"통계","prompt":"묶기: 지역","mode":"data_profile","inputs":[0],"memo":"지역별 합계와 평균을 모델 없이 계산합니다"},
{"title":"해석","prompt":"지역별 매출에서 눈에 띄는 점과 다음 달에 할 일을 쓰세요.\n묶기: 지역","mode":"data_answer","inputs":[0],"memo":"계산한 통계로만 해석합니다"}]}"#,
        en: r#"{"title":"Sales analysis","nodes":[
{"title":"Sales data","prompt":"region,product,sales,units\nSeoul,coffee,1200000,400\nBusan,coffee,800000,270\nSeoul,tea,450000,150\nDaegu,coffee,600000,200\nBusan,tea,300000,100","mode":"template","inputs":[],"memo":"Example CSV. Replace it with your data or attach a file"},
{"title":"Statistics","prompt":"group by: region","mode":"data_profile","inputs":[0],"memo":"Totals and averages per region, worked out without a model"},
{"title":"Reading","prompt":"What stands out in the sales by region, and what should be done next month?\ngroup by: region","mode":"data_answer","inputs":[0],"memo":"Reads the data only through the worked-out statistics"}]}"#,
    },
    Builtin {
        name: "메일에서 정보 뽑아 답장 채우기",
        about: "메일에서 이름·날짜·인원을 JSON으로 뽑아 정해진 확인 문자에 채웁니다",
        ready: Ready::Now,
        tags: &["추출", "템플릿"],
        ko: r#"{"title":"예약 확인","nodes":[
{"title":"받은 메일","prompt":"안녕하세요, 이서연입니다. 12월 28일 토요일 저녁 7시에 4명 예약하고 싶습니다. 창가 자리면 좋겠습니다.","mode":"template","inputs":[],"memo":"예시 메일입니다. 실제 메일로 바꾸세요"},
{"title":"정보 추출","prompt":"이름: 예약한 사람 이름\n날짜: 예약 날짜와 시각\n인원: 예약 인원 (number)","mode":"extract","inputs":[0],"memo":"이름·날짜·인원을 JSON으로 뽑습니다"},
{"title":"확인 문자","prompt":"{{정보 추출.이름}}님, {{정보 추출.날짜}} {{정보 추출.인원}}명 예약을 확인했습니다.","mode":"template","inputs":[1],"memo":"뽑은 값을 정해진 문장에 채웁니다 (모델 없음)"}]}"#,
        en: r#"{"title":"Booking confirmation","nodes":[
{"title":"Email","prompt":"Hello, this is Sarah Lee. I'd like to book a table for 4 on Saturday, December 28 at 7 p.m. A window seat would be lovely.","mode":"template","inputs":[],"memo":"An example email. Replace it with a real one"},
{"title":"Extract","prompt":"name: name of the person booking\ndate: date and time of the booking\nguests: number of guests (number)","mode":"extract","inputs":[0],"memo":"Pulls the name, date and guests out as JSON"},
{"title":"Confirmation","prompt":"Hi {{Extract.name}}, your booking for {{Extract.guests}} on {{Extract.date}} is confirmed.","mode":"template","inputs":[1],"memo":"Fills the values into a fixed message (no model)"}]}"#,
    },
    Builtin {
        name: "목록 펼쳐 항목마다 처리",
        about: "목록의 항목마다 같은 지시를 동시에 돌리고 결과를 표로 모읍니다",
        ready: Ready::Now,
        tags: &["항목별 반복"],
        ko: r#"{"title":"항목별 문구","nodes":[
{"title":"아이디어 목록","prompt":"평일 오후 음료 2+1 쿠폰\n동네 작가 그림 전시\n공부하는 손님을 위한 조용한 시간","mode":"template","inputs":[],"memo":"예시 목록입니다. 한 줄에 하나씩 바꿔 쓰세요"},
{"title":"항목별 문구","prompt":"다음 아이디어로 가게 안내판에 쓸 한 줄 문구를 쓰세요: {{item}}","mode":"map","inputs":[0],"memo":"항목마다 따로 돌리고 순서를 지킵니다"},
{"title":"표로","prompt":"아이디어와 문구를 두 열 표로 정리하세요.","mode":"table","inputs":[1],"memo":"결과를 표로 모읍니다"}]}"#,
        en: r#"{"title":"Copy per item","nodes":[
{"title":"Idea list","prompt":"Buy-two-get-one drinks on weekday afternoons\nAn exhibition of local artists' paintings\nQuiet hours for customers who study","mode":"template","inputs":[],"memo":"An example list. Replace it, one item per line"},
{"title":"Copy per item","prompt":"Write a one-line sign for the shop about this idea: {{item}}","mode":"map","inputs":[0],"memo":"Runs once per item and keeps the order"},
{"title":"As a table","prompt":"Put the ideas and their lines in a two-column table.","mode":"table","inputs":[1],"memo":"Gathers the results into a table"}]}"#,
    },
    Builtin {
        name: "평가하고 다시 쓰기",
        about: "초안을 평가해 통과 점수에 못 미치면 평가 의견을 붙여 다시 쓰게 합니다",
        ready: Ready::Now,
        tags: &["평가", "다시 쓰기"],
        ko: r#"{"title":"평가하고 다시 쓰기","nodes":[
{"title":"제품","prompt":"접이식 무선 충전 거치대 겸 보조배터리. 10,000mAh, 무게 180g, 손바닥만 한 크기.","mode":"template","inputs":[],"memo":"예시 제품입니다. 실제 제품 설명으로 바꾸세요"},
{"title":"초안","prompt":"제품의 홍보 문구를 한 문단 쓰세요.","mode":"normal","inputs":[0],"memo":"평가 의견을 받으면 다시 씁니다"},
{"title":"평가","prompt":"설득력, 간결함, 정확성","mode":"judge","inputs":[1],"pass_score":7,"retries":2,"memo":"7점 미만이면 초안을 두 번까지 다시 쓰게 합니다"}]}"#,
        en: r#"{"title":"Judge and rewrite","nodes":[
{"title":"Product","prompt":"A foldable wireless charging stand that is also a power bank. 10,000 mAh, 180 g, the size of a palm.","mode":"template","inputs":[],"memo":"An example product. Replace it with yours"},
{"title":"Draft","prompt":"Write one paragraph of ad copy for the product.","mode":"normal","inputs":[0],"memo":"Rewrites when the judge sends feedback"},
{"title":"Judge","prompt":"Persuasiveness, brevity, accuracy","mode":"judge","inputs":[1],"pass_score":7,"retries":2,"memo":"Below 7, has the draft rewritten up to twice"}]}"#,
    },
    Builtin {
        name: "지난번과 비교",
        about: "지난 실행에서 기억한 요약과 오늘 글을 비교해 달라진 점만 뽑고, 오늘 요약을 기억합니다",
        ready: Ready::Now,
        tags: &["기억"],
        ko: r#"{"title":"지난번과 비교","nodes":[
{"title":"지난 요약","prompt":"지난 요약","mode":"memory_read","inputs":[],"memo":"지난 실행에서 기억한 요약입니다 (처음에는 비어 있음)"},
{"title":"오늘 소식","prompt":"원두 수입 가격이 지난해보다 18% 올랐다는 발표가 나왔다. 업계는 내년 상반기에도 오름세가 이어질 것으로 본다. 일부 카페 체인은 다음 달부터 음료 가격을 200~300원 올리기로 했다.","mode":"template","inputs":[],"memo":"예시 글입니다. 실제 글로 바꾸거나 웹 노드로 바꾸세요"},
{"title":"새로운 점","prompt":"지난 요약과 오늘 소식을 비교해 새로 바뀐 점만 불릿으로 쓰세요. 지난 요약이 없으면 오늘 소식의 핵심을 쓰세요.","mode":"normal","inputs":[0,1],"memo":"지난번과 달라진 점만 뽑습니다"},
{"title":"오늘 요약","prompt":"오늘 소식을 다음 비교에 쓸 수 있게 3줄로 요약하세요.","mode":"summarize","inputs":[1],"memo":"다음 실행이 비교할 요약입니다"},
{"title":"요약 기억","prompt":"지난 요약","mode":"memory_write","inputs":[3],"memo":"요약을 기억합니다. 노드 예약을 켜면 정해진 때마다 비교합니다"}]}"#,
        en: r#"{"title":"Compare with last time","nodes":[
{"title":"Last summary","prompt":"last summary","mode":"memory_read","inputs":[],"memo":"The summary kept by the last run (empty the first time)"},
{"title":"Today's news","prompt":"Coffee bean import prices are reported up 18% on last year. The trade expects the rise to go on into the first half of next year. Some cafe chains will raise drink prices by 20 to 30 cents next month.","mode":"template","inputs":[],"memo":"An example text. Replace it, or put a web node here"},
{"title":"What's new","prompt":"Compare the last summary with today's news and list only what changed, as bullets. With no last summary, list today's key points.","mode":"normal","inputs":[0,1],"memo":"Picks out only what changed since last time"},
{"title":"Today's summary","prompt":"Summarize today's news in three lines, for the next comparison.","mode":"summarize","inputs":[1],"memo":"The summary the next run compares with"},
{"title":"Keep summary","prompt":"last summary","mode":"memory_write","inputs":[3],"memo":"Keeps the summary. With a node schedule on, it compares on every run"}]}"#,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::{PlanEnv, parse_plan_with};
    use crate::node::NodeMode;

    /// Modes that act outside the app: a built-in plan has none of them.
    const ACTS: &[NodeMode] = &[
        NodeMode::FileWrite,
        NodeMode::Http,
        NodeMode::Notify,
        NodeMode::SystemWrite,
        NodeMode::SubCanvas,
        NodeMode::Agent,
        NodeMode::Python,
    ];

    fn hangul(s: &str) -> bool {
        s.chars().any(|c| {
            ('\u{AC00}'..='\u{D7A3}').contains(&c) || ('\u{3131}'..='\u{318E}').contains(&c)
        })
    }

    /// Every plan, in both languages, reads with no warning (no repair, nothing that would not
    /// run as planned), names each node, starts from an example and not a "(… 입력)" blank, and
    /// gives every preset an instruction (an empty one is left out of the run).
    #[test]
    fn every_plan_is_clean_in_both_languages() {
        for b in BUILTIN {
            for lang in [Lang::Ko, Lang::En] {
                let plan = parse_plan_with(b.json(lang), &PlanEnv::default())
                    .unwrap_or_else(|e| panic!("{} {lang:?}: {e}", b.name));
                assert!(
                    plan.warnings.is_empty(),
                    "{} {lang:?}: {:?}",
                    b.name,
                    plan.warnings
                );
                assert!(!plan.title.is_empty(), "{}", b.name);
                for n in &plan.nodes {
                    assert!(
                        !n.memo.is_empty() && !n.title.is_empty(),
                        "{}: {n:?}",
                        b.name
                    );
                    assert!(
                        !n.prompt.trim().is_empty(),
                        "{}: {} has no prompt",
                        b.name,
                        n.title
                    );
                    assert!(
                        !n.prompt.contains("(주제를 입력)") && !n.prompt.contains("붙여 넣으세요"),
                        "{}: {} still asks for its input",
                        b.name,
                        n.title
                    );
                    assert!(
                        !ACTS.contains(&n.mode),
                        "{}: {} acts outside",
                        b.name,
                        n.title
                    );
                }
            }
        }
    }

    /// The English plans have no Korean left in them, and both versions have the same shape:
    /// the same modes, links, branch places and pass scores.
    #[test]
    fn the_english_plans_match_the_korean_ones() {
        for b in BUILTIN {
            assert!(!hangul(b.en), "{}: Korean in the English plan", b.name);
            let ko = parse_plan_with(b.ko, &PlanEnv::default()).unwrap();
            let en = parse_plan_with(b.en, &PlanEnv::default()).unwrap();
            assert_eq!(ko.nodes.len(), en.nodes.len(), "{}", b.name);
            for (k, e) in ko.nodes.iter().zip(&en.nodes) {
                let same_mode = k.mode == e.mode
                    || (k.mode == NodeMode::TranslateEn && e.mode == NodeMode::TranslateKo);
                assert!(same_mode, "{}: {} / {}", b.name, k.title, e.title);
                assert_eq!(k.inputs, e.inputs, "{}: {}", b.name, k.title);
                assert_eq!(
                    k.branch.is_some(),
                    e.branch.is_some(),
                    "{}: {}",
                    b.name,
                    k.title
                );
                assert_eq!(
                    (k.pass_score, k.retries),
                    (e.pass_score, e.retries),
                    "{}",
                    b.name
                );
            }
            // A screen in another language takes the English plan.
            assert_eq!(b.json(Lang::De), b.en);
            assert_eq!(b.json(Lang::Ko), b.ko);
        }
    }

    /// The names, lines, labels and tags shown in the library are i18n keys with English.
    #[test]
    fn what_the_library_shows_is_translated() {
        let mut keys: Vec<&str> = Vec::new();
        for b in BUILTIN {
            keys.extend([b.name, b.about, b.ready.label()]);
            keys.extend(b.tags);
        }
        for key in keys {
            assert_ne!(crate::i18n::t(Lang::En, key), key, "no English for {key}");
            assert!(!hangul(crate::i18n::t(Lang::En, key)), "{key}");
        }
        let names: Vec<&str> = BUILTIN.iter().map(|b| b.name).collect();
        let mut unique = names.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(names.len(), unique.len(), "two plans with one name");
    }

    use crate::app::tests::headless_app;
    use crate::state::App;
    use eframe::egui;

    fn index_of(name: &str) -> usize {
        BUILTIN.iter().position(|b| b.name == name).expect(name)
    }

    /// Adds sample `name` the way the library does (load → preview → add) on a fresh canvas
    /// in `lang`, runs everything on the offline demo provider and waits until the run ends
    /// or only a person's approval is left. Checks what every run must show: no warning in
    /// the preview, every node added, none left out for an empty prompt, none failed.
    fn run_sample(lang: Lang, name: &str) -> App {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        app.config.lang = lang;
        app.config.mode = crate::store::RunMode::Chain;
        app.load_sample(index_of(name));
        let preview = app.blueprint_preview.as_ref().expect("a preview");
        assert!(
            preview.plan.warnings.is_empty(),
            "{name}: {:?}",
            preview.plan.warnings
        );
        let planned = preview.plan.nodes.len();
        assert_eq!(app.add_blueprint_preview(), planned, "{name}");
        assert!(
            app.nodes
                .iter()
                .all(|n| !n.mode.needs_prompt() || !n.prompt.trim().is_empty())
        );
        app.run_batch();
        let start = std::time::Instant::now();
        loop {
            app.poll_jobs();
            let waiting_on_people = !app.approvals.is_empty()
                && app.pending.keys().all(|id| app.approvals.contains_key(id));
            if (!app.batch.is_active() && app.pending.is_empty()) || waiting_on_people {
                break;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(60),
                "{name} hung"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for n in &app.nodes {
            assert!(
                !crate::node::is_failed_output(&n.output),
                "{name}: {} failed: {}",
                n.title,
                n.output
            );
        }
        app
    }

    fn node<'a>(app: &'a App, title: &str) -> &'a crate::node::PromptNode {
        app.nodes
            .iter()
            .find(|n| n.title == title)
            .unwrap_or_else(|| panic!("no {title}"))
    }

    /// The cards a plan put on the canvas: none in Korean on an English screen.
    fn no_korean_on_the_cards(app: &App) {
        for n in &app.nodes {
            for text in [&n.title, &n.prompt, &n.memo] {
                assert!(!hangul(text), "{}: {text}", n.title);
            }
        }
    }

    #[test]
    fn the_chain_samples_run_to_the_end() {
        for name in ["기사 요약 → 번역 → 검수", "아이디어 → 장단점 → 실행 계획"]
        {
            for lang in [Lang::Ko, Lang::En] {
                let app = run_sample(lang, name);
                assert!(
                    app.nodes.iter().all(|n| !n.output.trim().is_empty()),
                    "{name} {lang:?}"
                );
                if lang == Lang::En {
                    no_korean_on_the_cards(&app);
                }
            }
        }
    }

    #[test]
    fn the_judge_samples_pick_and_send_back() {
        for lang in [Lang::Ko, Lang::En] {
            let app = run_sample(lang, "초안 3개 → 평가로 최선 고르기");
            let judge = app
                .nodes
                .iter()
                .find(|n| n.mode == NodeMode::Judge)
                .unwrap();
            assert!(!judge.output.trim().is_empty());
            let app = run_sample(lang, "평가하고 다시 쓰기");
            let judge = app
                .nodes
                .iter()
                .find(|n| n.mode == NodeMode::Judge)
                .unwrap();
            assert_eq!(
                (judge.pass_score, judge.retries),
                (7.0, 2),
                "the plan's pass score"
            );
            // The demo always scores 5: the draft was sent back with the judge's feedback.
            let draft = &app.nodes[1];
            assert!(
                draft.prev_output.is_some(),
                "{lang:?}: the draft was not sent back"
            );
            if lang == Lang::En {
                no_korean_on_the_cards(&app);
            }
        }
    }

    /// The inquiry with a refund and an error goes down the urgent branch in both languages:
    /// the reply is drafted and waits for a person; the summary of the other branch is skipped.
    #[test]
    fn the_inquiry_sample_takes_the_urgent_branch_and_waits_for_a_person() {
        for (lang, reply, check, summary) in [
            (Lang::Ko, "답장 초안", "보내기 전 확인", "요약"),
            (Lang::En, "Reply draft", "Check before sending", "Summary"),
        ] {
            let app = run_sample(lang, "문의 분류 → 승인 → 답장");
            assert!(!node(&app, reply).output.trim().is_empty(), "{lang:?}");
            assert!(!node(&app, reply).branch_skipped, "{lang:?}");
            assert!(
                node(&app, summary).branch_skipped,
                "{lang:?}: the other branch ran"
            );
            assert!(
                app.approvals.contains_key(&node(&app, check).id),
                "{lang:?}: no approval"
            );
            if lang == Lang::En {
                no_korean_on_the_cards(&app);
            }
        }
        let app = run_sample(Lang::Ko, "이메일 초안 → 다듬기 → 승인");
        assert_eq!(app.approvals.len(), 1, "the email waits for a person");
    }

    /// The statistics are worked out, not written by the demo: the region totals are there.
    #[test]
    fn the_data_sample_works_out_the_real_numbers() {
        for (lang, title, seoul) in [
            (Lang::Ko, "통계", "서울"),
            (Lang::En, "Statistics", "Seoul"),
        ] {
            let app = run_sample(lang, "판매 데이터 → 정확한 통계 → 해석");
            let stats = &node(&app, title).output;
            assert!(stats.contains(seoul), "{lang:?}: {stats}");
            assert!(
                stats.contains("1,650,000") || stats.contains("1650000"),
                "{lang:?}: Seoul's total is 1,650,000: {stats}"
            );
            assert!(
                stats.contains("3,350,000") || stats.contains("3350000"),
                "{lang:?}: the total is 3,350,000: {stats}"
            );
        }
    }

    /// The extracted values fill the fixed message: no place is left unfilled.
    #[test]
    fn the_extract_sample_fills_its_message() {
        for (lang, title) in [(Lang::Ko, "확인 문자"), (Lang::En, "Confirmation")] {
            let app = run_sample(lang, "메일에서 정보 뽑아 답장 채우기");
            let out = &node(&app, title).output;
            assert!(
                !out.contains("{{") && !out.trim().is_empty(),
                "{lang:?}: {out}"
            );
        }
    }

    /// Each item of the list is its own run, in order, and the table gathers them.
    #[test]
    fn the_list_sample_runs_once_per_item() {
        for (lang, map, table) in [
            (Lang::Ko, "항목별 문구", "표로"),
            (Lang::En, "Copy per item", "As a table"),
        ] {
            let app = run_sample(lang, "목록 펼쳐 항목마다 처리");
            let out = &node(&app, map).output;
            assert!(
                out.matches("\n").count() >= 2 || out.contains("3"),
                "{lang:?}: {out}"
            );
            assert!(!node(&app, table).output.trim().is_empty());
        }
    }

    /// The first run goes on with nothing remembered; the second reads what the first kept.
    #[test]
    fn the_memory_sample_reads_what_the_last_run_kept() {
        for (lang, last, today) in [
            (Lang::Ko, "지난 요약", "오늘 요약"),
            (Lang::En, "Last summary", "Today's summary"),
        ] {
            let mut app = run_sample(lang, "지난번과 비교");
            let kept = node(&app, today).output.clone();
            assert!(!kept.trim().is_empty());
            app.run_batch();
            let start = std::time::Instant::now();
            loop {
                app.poll_jobs();
                if !app.batch.is_active() && app.pending.is_empty() {
                    break;
                }
                assert!(start.elapsed() < std::time::Duration::from_secs(60), "hung");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let read = &node(&app, last).output;
            assert!(
                read.contains(kept.trim()),
                "{lang:?}: the second run read {read:?}"
            );
        }
    }

    /// The web plan is marked as needing the internet, and is not run here.
    /// A plan's pass score and retries reach the judge it adds (values other than the
    /// app's defaults, so a plan that set none would not pass).
    #[test]
    fn a_plans_pass_score_and_retries_reach_its_judge() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        let plan = r#"{"title":"t","nodes":[
{"title":"a","prompt":"draft","mode":"normal","inputs":[]},
{"title":"j","prompt":"clarity","mode":"judge","inputs":[0],"pass_score":6,"retries":5}]}"#;
        app.load_blueprint_json("t", plan);
        assert_eq!(app.add_blueprint_preview(), 2);
        let judge = app
            .nodes
            .iter()
            .find(|n| n.mode == NodeMode::Judge)
            .unwrap();
        assert_eq!((judge.pass_score, judge.retries), (6.0, 5));
    }

    /// Each plan's command in the palette loads that plan into the blueprint window.
    #[test]
    fn a_sample_command_loads_its_plan() {
        let ctx = egui::Context::default();
        let (mut app, _frame) = headless_app(&ctx);
        let i = index_of("문의 분류 → 승인 → 답장");
        app.run_command(crate::commands::Cmd::Sample(i as u8), true);
        assert!(app.blueprint_open);
        let preview = app.blueprint_preview.as_ref().expect("no preview");
        assert_eq!(preview.plan.nodes.len(), {
            let v: serde_json::Value = serde_json::from_str(BUILTIN[i].ko).unwrap();
            v["nodes"].as_array().unwrap().len()
        });
    }

    #[test]
    fn the_web_sample_says_it_needs_the_internet() {
        let web = &BUILTIN[index_of("웹 조사 → 정리 → 보고서")];
        assert_eq!(web.ready, Ready::Internet);
        let others = BUILTIN
            .iter()
            .filter(|b| b.ready == Ready::Internet)
            .count();
        assert_eq!(others, 1, "only the web plan goes online");
    }
}
