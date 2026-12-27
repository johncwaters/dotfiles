use crate::language::Language::{Dart, Python, Rust, Tsx, TypeScript};
use crate::rule::{Passing, Rewrite};

pub const VAGUE_REWRITES: &[Rewrite] = &[
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "const data = fetchInvoices();\nrows.map((x) => x.total);",
        write: "const unpaidInvoices = fetchInvoices();\nrows.map((invoice) => invoice.total);",
    },
    Rewrite {
        languages: &[Python],
        refused: "result = fetch_invoices()\nfor x in result:\n    send(x)",
        write: "unpaid_invoices = fetch_invoices()\nfor invoice in unpaid_invoices:\n    send(invoice)",
    },
    Rewrite { languages: &[Python], refused: "match event:\n    case Paid() as res:\n        send(res)", write: "match event:\n    case Paid() as payment:\n        send(payment)" },
    Rewrite {
        languages: &[Rust],
        refused: "fn load() {\n    let data = fetch();\n    data.iter().map(|x| x.total);\n}",
        write: "fn load() {\n    let unpaid_invoices = fetch();\n    unpaid_invoices.iter().map(|invoice| invoice.total);\n}",
    },
    Rewrite {
        languages: &[Dart],
        refused: "final data = await fetchInvoices();\nfinal totals = data.map((x) => x.total);",
        write: "final unpaidInvoices = await fetchInvoices();\nfinal totals = unpaidInvoices.map((invoice) => invoice.total);",
    },
];

pub const BOOLEAN_REWRITES: &[Rewrite] = &[
    Rewrite { languages: &[TypeScript, Tsx], refused: "let settled = false;", write: "let isSettled = false;" },
    Rewrite { languages: &[Python], refused: "def load(strict: bool = False) -> None:\n    pass", write: "def load(is_strict: bool = False) -> None:\n    pass" },
    Rewrite { languages: &[Rust], refused: "fn load(ready: bool) {}", write: "fn load(is_ready: bool) {}" },
    Rewrite { languages: &[Dart], refused: "void load({required bool ready}) {}", write: "void load({required bool isReady}) {}" },
];

pub const DURATION_REWRITES: &[Rewrite] = &[
    Rewrite { languages: &[TypeScript, Tsx], refused: "export const requestTimeout = 5000;", write: "export const requestTimeoutMs = 5000;" },
    Rewrite { languages: &[TypeScript, Tsx], refused: "class Client {\n  private retryDelay = 5000;\n}", write: "class Client {\n  private retryDelayMs = 5000;\n}" },
    Rewrite { languages: &[Python], refused: "RETRY_DELAY = 5", write: "RETRY_DELAY_SECONDS = 5" },
    Rewrite { languages: &[Python], refused: "def load(retry_delay: int = 5) -> None:\n    pass", write: "def load(retry_delay_seconds: int = 5) -> None:\n    pass" },
    Rewrite {
        languages: &[Python],
        refused: "class Client(Base):\n    def __init__(self, timeout: int = 5) -> None:\n        pass",
        write: "class Client(Base):\n    def __init__(self, timeout_seconds: int = 5) -> None:\n        pass",
    },
    Rewrite { languages: &[Python], refused: "ERROR_TOAST_DURATION = 5000", write: "ERROR_TOAST_DURATION_MS = 5000" },
    Rewrite { languages: &[Python], refused: "SECOND_RETRY_DELAY = 5", write: "SECOND_RETRY_DELAY_SECONDS = 5" },
    Rewrite { languages: &[Rust], refused: "const TIMEOUT: u64 = 30;", write: "const TIMEOUT_SECONDS: u64 = 30;" },
    Rewrite { languages: &[Dart], refused: "const int retryDelay = 500;", write: "const int retryDelayMs = 500;" },
];

pub const NAMED: &[Passing] = &[
    Passing { languages: &[TypeScript, Tsx], code: "for (let i = 0; i < rows.length; i++) { for (let j = 0; j < i; j++) {} }" },
    Passing { languages: &[TypeScript, Tsx], code: "const { data } = await client.get(url);\nconst render = ({ data }) => data.title;" },
    Passing { languages: &[TypeScript, Tsx], code: "const label = 'const data = 1';\nconst sizes = { data: 1 };" },
    Passing { languages: &[TypeScript, Tsx], code: "test('loads', { timeout: limit() }, async (t) => { await t.test('part', t => t.plan(1)); });" },
    Passing { languages: &[TypeScript, Tsx], code: "export default { data() { return { deck: null }; } };" },
    Passing { languages: &[TypeScript, Tsx], code: "class Hack extends Rule {\n  override result(): number {\n    return 1;\n  }\n}" },
    Passing { languages: &[Python], code: "for i in range(rows):\n    send(payload=rows[i], data=None)" },
    Passing { languages: &[Python], code: "for i, (low, high) in enumerate(pairs):\n    send(i, low, high)" },
    Passing { languages: &[TypeScript, Tsx, Python], code: "π = 3.14" },
    Passing { languages: &[Python], code: "class Reply:\n    data: bytes" },
    Passing { languages: &[Python], code: "class Field(BaseField):\n    def to_internal_value(self, data: object) -> object:\n        return data" },
    Passing { languages: &[Python], code: "from typing import ParamSpec, TypeVar\nT = TypeVar('T')\nP = ParamSpec('P')" },
    Passing { languages: &[Rust], code: "impl Load for Deck {\n    fn data(&self) {\n        for i in 0..3 {\n            self.data.push(i);\n        }\n    }\n}" },
    Passing { languages: &[Rust], code: "fn load() {\n    match color {\n        Color::Red => 1,\n        Card { data, .. } => 2,\n    };\n}" },
    Passing { languages: &[Dart], code: "for (var i = 0; i < rows.length; i++) {\n  send(rows[i], data: null);\n}" },
    Passing { languages: &[Dart], code: "class DeckPage extends Page {\n  @override\n  void load(Object data) {}\n}" },
];

pub const ASSERTING: &[Passing] = &[
    Passing { languages: &[TypeScript, Tsx], code: "const hasOwner = invoice.owner !== null;\nconst crossesPage = mark.end > page.end;" },
    Passing { languages: &[TypeScript, Tsx], code: "const label = isPaid === true ? paidLabel : dueLabel;\nconst badge = createBadge(cards.length > 9, theme);" },
    Passing { languages: &[TypeScript, Tsx], code: "export const prerender = true;" },
    Passing { languages: &[TypeScript], code: "type Listener = (open: boolean) => void;" },
    Passing { languages: &[Python], code: "DEBUG = True\n\nclass Meta:\n    abstract = True" },
    Passing { languages: &[Rust], code: "fn load() {\n    let mask = !(alignment - 1);\n    let mut checksum = !0u32;\n}" },
    Passing { languages: &[Dart], code: "typedef Toggle = void Function(bool selected);\nfinal bool isPaid = true;" },
];

pub const MEASURED: &[Passing] = &[
    Passing { languages: &[TypeScript, Tsx], code: "export const maxDuration = 60;\nexport const streamTimeout = 5_000;\nconst timeout = readTimeout();" },
    Passing { languages: &[Python], code: "retry_delay = read_delay()\n\nclass ExitCode(IntEnum):\n    TIMEOUT = 124\n\nEXIT_TIMEOUT = 124\nHTTP_504_GATEWAY_TIMEOUT = 504" },
    Passing { languages: &[Python], code: "class Lock(BaseLock):\n    @override\n    def acquire(self, blocking=True, timeout=-1):\n        pass" },
    Passing { languages: &[TypeScript, Tsx], code: "class Page extends Player {\n  duration = 60;\n}" },
    Passing { languages: &[Rust], code: "fn load(timeout_ms: u64, delay: Duration) {}" },
    Passing { languages: &[Dart], code: "final timeout = Duration(seconds: 1);" },
    Passing { languages: &[TypeScript, Tsx, Python], code: "SECONDS_WHEN_SERVER_GIVES_NO_DELAY = 5" },
    Passing { languages: &[Rust], code: "const MAX_SECONDS_OF_DELAY: u64 = 5;" },
];
