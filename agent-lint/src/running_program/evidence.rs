use super::python_names::FullNames;
use super::script_modules::{RunningModules, replaced_globals};
use super::source::Source;
use crate::language::Language::{self, C, CSharp, Dart, GdScript, Go, Groovy, Java, Kotlin, Php, Python, Ruby, Rust, Scala, Swift, Tsx, TypeScript};
use crate::pattern::Pattern;
use std::collections::HashSet;

const DART_FRAMES: [&str; 3] = ["MaterialApp", "CupertinoApp", "WidgetsApp"];

static BASE_THAT_RUNS_THE_PROGRAM: Pattern = Pattern::new(r"\bclass\s+\w+(?:\s*<[^{]{0,200}>)?\s*(?:\([^{()]*\))?\s*(?:extends|[:<(])\s*[\w.\\]*(?:Integration|E2E|EndToEnd|Functional|Acceptance)\w*");

static SCRIPT_GLOBAL: Pattern = Pattern::new(r"(?:^|[^\w$.])(fetch)\s*\(|\bnew\s+(WebSocket|EventSource|Worker)\b");
static SCRIPT_CALL: Pattern = Pattern::new(concat!(
    r"\bBun\.(?:spawn|spawnSync|serve|connect|listen|\$)|\bDeno\.(?:Command|serve|connect|listen)\b|\bcreate(?:Secure)?Server\s*\(",
    r"|\b(?:app|server|fastify|api|router)\.(?:inject|listen|request)\s*\(|\bcy\.\w+\s*\(|\bprocess\.execPath\b",
    r"|\b(?:start|launch|spawn|boot|serve|run|with)\w*(?:Server|App|Process|Browser|C[Ll][Ii]|Daemon)\s*\(|\brender\w*\(\s*<App\b",
));
static SCRIPT_PROCESS_CALL: Pattern = Pattern::new(r"(?:^|[^\w$.])(?:spawn(?:Sync)?|execFile\w*|execSync|execa\w*|fork)\s*\(");
static PYTHON_CALL: Pattern = Pattern::new(concat!(
    r"\bsubprocess\.(?:run|Popen|call|check_call|check_output)\(|\bPopen\(|\bos\.(?:system|popen|spawn\w*|posix_spawn\w*)\(|\bcreate_subprocess_\w+\(|\b(?:pexpect|playwright|selenium|testcontainers)\b",
    r"|\b(?:CliRunner|TestClient|APIClient|AsyncClient|RequestsClient)\(|\bself\.(?:\w+_)?client\.\w+\(|\bLiveServerTestCase\b|\btest_client\(",
    r"|\b(?:requests|httpx)\.(?:get|post|put|patch|delete|head|request|stream|Client|Session)\(|\burlopen\(|\bsocket\.(?:socket|create_connection)\(",
    r"|\b(?:\w*HTTPServer|TCPServer|make_server|start_server|HTTPS?Connection|MongoClient)\(|\buvicorn\.\w+\(|\basyncio\.open_\w*connection\(|\bredis\.(?:asyncio\.)?(?:Redis|StrictRedis|from_url)\(",
    r"|\b(?:psycopg\w*|asyncpg|aiomysql|pymysql|websockets?)\.(?:connect|create_pool|create_connection)\(|\baiohttp\.(?:ClientSession|request)\(|\bgrpc\.(?:aio\.)?(?:in)?secure_channel\(",
    r"|\bdef\s+test\w*\([^)]*\b(?:live_server|page|browser|runner|cli|(?:\w+_)?(?:client|server|runner))\b",
));
static RUST_CALL: Pattern = Pattern::new(concat!(
    r"\bCommand::(?:new|cargo_bin)\(|\bcargo_bin(?:_cmd)?!|\b(?:Tcp|Unix)(?:Listener|Stream)::|\b(?:reqwest|assert_cmd|trycmd|testcontainers|fantoccini|thirtyfour|headless_chrome)::",
    r"|\b(?:Test|Mock)Server::|\baxum::serve\(|\.oneshot\(|\bsqlx::test\b",
));
static RUST_BUILT_PROGRAM: Pattern = Pattern::new(r#"\benv!\(\s*"CARGO_BIN_EXE_"#);
static RUST_TEST_CODE: Pattern = Pattern::new(r"(?>#\[cfg\((?:test|(?:all|any)\([^)]*\btest\b[^)]*\))\)\]\s*(?:#\[[^\]]*\]\s*)*)(?!(?:pub(?:\([^)]*\))?\s+)?(?:mod\s+\w+\s*;|use\b|extern\b))");
static RUST_LONE_TEST: Pattern = Pattern::new(r"#\[cfg\([^\]]*\btest\b[\s\S]*?(#\[\s*(?:\w+::)*test\b)");
static GO_CALL: Pattern = Pattern::new(concat!(
    r"\bexec\.Command(?:Context)?\(|\bos\.StartProcess\(|\bhttptest\.New\w*Server\(|\.ServeHTTP\(|\bhttp\.(?:Get|Post|PostForm|Head|ListenAndServe)\(|\b(?:net|tls|rpc)\.(?:Listen|Dial)\w*\(",
    r"|\bhttp\.DefaultClient\b|\bhttp\.Client\{\s*(?:\}|Timeout\b)",
    r"|\bgrpc\.(?:NewClient|Dial\w*)\(|\bsql\.Open\(|\bpgx(?:pool)?\.(?:Connect|New)\w*\(|\b(?:testcontainers|dockertest|chromedp|testscript)\.",
));
static JVM_CALL: Pattern = Pattern::new(concat!(
    r"getRuntime\(\)\s*\.exec\(|@(?:SpringBootTest|WebMvcTest|MicronautTest|QuarkusTest|HiltAndroidTest|Testcontainers)\b",
    r"|\b(?:testApplication|embeddedServer|createAndroidComposeRule|onView)\b|\bActivityScenario\w*\b|\bUiDevice\b",
));
static JVM_CLIENT: Pattern = Pattern::new(concat!(
    r"\b(ProcessBuilder|TestRestTemplate|WebTestClient|MockMvc|RestAssured|MockWebServer|HttpClient|OkHttpClient|WebDriver|Playwright|HttpServer|ServerSocket|GenericContainer",
    r"|PostgreSQLContainer)\b",
));
static JVM_REPLACEMENT: Pattern = Pattern::new(r"(?:@(?:Mock|MockK|RelaxedMockK|MockBean|MockkBean|MockitoBean|Spy\w*|Captor)\b|(?i:\b(?:mockk?|stub)\s*[(<]))[^;{}]{0,120}");
static CSHARP_CALL: Pattern = Pattern::new(
    r"\bProcess\.Start\(|\b(?:WebApplicationFactory|TestServer|HttpClient|IPlaywright|IWebDriver|ChromeDriver|TcpListener|TcpClient|DistributedApplicationTestingBuilder)\b|\bTestcontainers\.",
);
static SWIFT_CALL: Pattern = Pattern::new(r"\bXCUIApplication\(|\bProcess\(\)|\bURLSession\b|\bNW(?:Listener|Connection)\(|\bapp\.test(?:able)?\(");
static DART_CALL: Pattern = Pattern::new(concat!(
    r"\bProcess\.(?:run|runSync|start)\(|\b(?:HttpServer|ServerSocket)\.bind\(|\bHttpClient\(|\bhttp\.(?:get|post|put|patch|delete|Client)\(|\b(?:Web)?Socket\.connect\(",
    r"|\bIntegrationTestWidgetsFlutterBinding\b|\bFlutterDriver\b|\bpatrolTest\(|\bapp\.main\(|\bpuppeteer\.",
));
static DART_APP: Pattern = Pattern::new(r"\b([A-Z]\w*App)\(");
static PHP_CALL: Pattern = Pattern::new(
    r"\b(?:proc_open|shell_exec|passthru|exec)\(|\bnew\s+Process\(|\bcreateClient\(|\$this->(?:get|post|put|patch|delete|json|\w+Json|artisan|call|browse|visit)\(|\bGuzzleHttp\b|\bPanther\b",
);
static RUBY_CALL: Pattern = Pattern::new(concat!(
    r"\bOpen3\.|(?m:^|[^\w.])(?:system|spawn|exec|visit)[ (]|\b(?:Capybara|Selenium|TCPServer|TCPSocket)\b|\bNet::HTTP\b|\bRack::Test\b",
    r"|\b(?:ActionDispatch::IntegrationTest|ApplicationSystemTestCase)\b|\btype:\s*:(?:request|feature|system)\b",
));
static GDSCRIPT_CALL: Pattern = Pattern::new(r"\bOS\.(?:execute\w*|create_process)\(|\bscene_runner\(|\bchange_scene_to_\w+\(|\b(?:HTTPRequest|HTTPClient|TCPServer|StreamPeerTCP)\b");
static C_CALL: Pattern =
    Pattern::new(r"\b(?:popen|posix_spawnp?|v?fork|execv\w*|execl\w*|system|CreateProcess\w*|socket|curl_easy_init)\s*\(|\b(?:QProcess|QTcpServer)\b|\bboost::process\b|\bbp::child\b");

fn drives_from_a_script(source: &Source) -> bool {
    let (code, modules) = (&source.code, RunningModules::read(source));
    let replaced = replaced_globals(source);
    let is_real = |name: &str| !name.is_empty() && !replaced.contains(&name);
    modules.are_real
        || SCRIPT_CALL.matches(code)
        || !modules.start_no_process && SCRIPT_PROCESS_CALL.matches(code)
        || SCRIPT_GLOBAL.captures_in(code).iter().any(|found| is_real(found.group(1)) || is_real(found.group(2)))
}

pub fn drives_from_python(code: &str, full_names: &FullNames) -> bool {
    PYTHON_CALL.matches(code) || PYTHON_CALL.matches(&full_names.of_the_calls_in(code))
}

pub fn drives_from_go(code: &str) -> bool {
    GO_CALL.matches(code)
}

fn drives_from_dart(code: &str) -> bool {
    let is_the_whole_app = |name: &str| !DART_FRAMES.contains(&name) && !name.contains("Test");
    DART_CALL.matches(code) || DART_APP.captures_in(code).iter().any(|found| is_the_whole_app(found.group(1)))
}

fn drives_from_the_jvm(code: &str) -> bool {
    let replaced: HashSet<&str> = JVM_REPLACEMENT.ranges_in(code).into_iter().flat_map(|range| code[range].split(|letter: char| !letter.is_alphanumeric())).collect();
    JVM_CALL.matches(code) || JVM_CLIENT.captures_in(code).iter().any(|found| !replaced.contains(found.group(1)))
}

fn start_of_rust_tests(code: &str) -> usize {
    let lone_test = || RUST_LONE_TEST.captures_in(code).first().map(|found| found.range.end - found.group(1).len());
    RUST_TEST_CODE.first_in(code).map(|found| found.start).or_else(lone_test).unwrap_or(0)
}

fn drives_from_rust(source: &Source) -> bool {
    let start = start_of_rust_tests(&source.code);
    RUST_CALL.matches(&source.code[start..]) || RUST_BUILT_PROGRAM.matches(&source.text[start..])
}

pub fn shows_a_running_program(language: Language, source: &Source) -> bool {
    let code = &source.code;
    let is_shown = match language {
        TypeScript | Tsx => return drives_from_a_script(source),
        Rust => return drives_from_rust(source),
        Python => drives_from_python(code, &FullNames::read(code)),
        Go => drives_from_go(code),
        Java | Kotlin | Scala | Groovy => drives_from_the_jvm(code),
        CSharp => CSHARP_CALL.matches(code),
        Swift => SWIFT_CALL.matches(code),
        Dart => drives_from_dart(code),
        Php => PHP_CALL.matches(code),
        Ruby => RUBY_CALL.matches(code),
        GdScript => GDSCRIPT_CALL.matches(code),
        C => C_CALL.matches(code),
        _ => false,
    };
    is_shown || BASE_THAT_RUNS_THE_PROGRAM.matches(code)
}
