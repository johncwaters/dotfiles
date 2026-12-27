use crate::language::Language::{C, CSharp, Dart, GdScript, Go, Groovy, Java, Kotlin, Php, Python, Ruby, Rust, Scala, Swift, Tsx, TypeScript};
use crate::rule::{Passing, Rewrite};

pub const REWRITES: &[Rewrite] = &[
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "test(\"adds the prices\", () => {\n  assert.equal(totalOf([2, 3]), 5);\n});",
        write: "import { execFileSync } from \"node:child_process\";\n\ntest(\"prints the total of a cart\", () => {\n  assert.equal(execFileSync(\"node\", [\"cart.mjs\", \"2\", \"3\"], { encoding: \"utf8\" }), \"5\\n\");\n});",
    },
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "expect(await page.locator(\"table\").innerHTML()).toMatchSnapshot();",
        write: "await expect(page.getByRole(\"cell\", { name: \"Total\" })).toHaveText(\"5\");",
    },
    Rewrite {
        languages: &[Python],
        refused: "def test_adds_the_prices() -> None:\n    assert total_of([2, 3]) == 5",
        write: "def test_prints_the_total_of_a_cart() -> None:\n    printed = subprocess.run([\"cart\", \"2\", \"3\"], capture_output=True, check=True, text=True).stdout\n    assert printed == \"5\\n\"",
    },
    Rewrite {
        languages: &[Rust],
        refused: "#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds_the_prices() {\n        assert_eq!(total_of(&[2, 3]), 5);\n    }\n}",
        write: "#[test]\nfn prints_the_total_of_a_cart() {\n    let output = Command::new(env!(\"CARGO_BIN_EXE_cart\")).args([\"2\", \"3\"]).output().unwrap();\n    assert_eq!(output.stdout, b\"5\\n\");\n}",
    },
    Rewrite {
        languages: &[Go],
        refused: "func TestAddsThePrices(t *testing.T) {\n\tif TotalOf(2, 3) != 5 {\n\t\tt.Fail()\n\t}\n}",
        write: "func TestPrintsTheTotalOfACart(t *testing.T) {\n\tprinted, err := exec.Command(\"cart\", \"2\", \"3\").Output()\n\tif err != nil || string(printed) != \"5\\n\" {\n\t\tt.Fatal(err, printed)\n\t}\n}",
    },
    Rewrite {
        languages: &[Java, Groovy],
        refused: "@Test\nvoid addsThePrices() {\n  assertEquals(5, totalOf(2, 3));\n}",
        write: "@Test\nvoid printsTheTotalOfACart() throws Exception {\n  Process cart = new ProcessBuilder(\"cart\", \"2\", \"3\").start();\n  assertEquals(\"5\\n\", new String(cart.getInputStream().readAllBytes()));\n}",
    },
    Rewrite {
        languages: &[Kotlin],
        refused: "@Test\nfun addsThePrices() {\n  assertEquals(5, totalOf(2, 3))\n}",
        write: "@Test\nfun printsTheTotalOfACart() {\n  val cart = ProcessBuilder(\"cart\", \"2\", \"3\").start()\n  assertEquals(\"5\\n\", cart.inputStream.bufferedReader().readText())\n}",
    },
    Rewrite {
        languages: &[Scala],
        refused: "test(\"adds the prices\") {\n  assert(totalOf(2, 3) == 5)\n}",
        write: "test(\"prints the total of a cart\") {\n  val cart = new ProcessBuilder(\"cart\", \"2\", \"3\").start()\n  assert(Source.fromInputStream(cart.getInputStream).mkString == \"5\\n\")\n}",
    },
    Rewrite {
        languages: &[CSharp],
        refused: "[Fact]\npublic void AddsThePrices() => Assert.Equal(5, TotalOf(2, 3));",
        write: "[Fact]\npublic async Task AnswersTheTotalOfACart()\n{\n    using var client = new WebApplicationFactory<Program>().CreateClient();\n    Assert.Equal(\"5\", await client.GetStringAsync(\"/total?prices=2,3\"));\n}",
    },
    Rewrite {
        languages: &[Swift],
        refused: "func testAddsThePrices() {\n  XCTAssertEqual(totalOf([2, 3]), 5)\n}",
        write: "func testShowsTheTotalOfACart() {\n  let app = XCUIApplication()\n  app.launch()\n  XCTAssertTrue(app.staticTexts[\"Total 5\"].exists)\n}",
    },
    Rewrite {
        languages: &[Dart],
        refused: "test('adds the prices', () {\n  expect(totalOf([2, 3]), 5);\n});",
        write: "test('prints the total of a cart', () async {\n  final cart = await Process.run('dart', ['run', 'cart', '2', '3']);\n  expect(cart.stdout, '5\\n');\n});",
    },
    Rewrite {
        languages: &[Php],
        refused: "public function testAddsThePrices(): void {\n    $this->assertSame(5, totalOf([2, 3]));\n}",
        write: "public function testAnswersTheTotalOfACart(): void {\n    $this->get('/total?prices=2,3')->assertSee('5');\n}",
    },
    Rewrite {
        languages: &[Ruby],
        refused: "it \"adds the prices\" do\n  expect(total_of([2, 3])).to eq(5)\nend",
        write: "it \"prints the total of a cart\" do\n  printed, = Open3.capture2(\"cart\", \"2\", \"3\")\n  expect(printed).to eq(\"5\\n\")\nend",
    },
    Rewrite {
        languages: &[GdScript],
        refused: "func test_adds_the_prices():\n    assert_eq(total_of([2, 3]), 5)",
        write: "func test_shows_the_total_of_a_cart():\n    var runner = scene_runner(\"res://cart.tscn\")\n    await runner.simulate_frames(2)\n    assert_str(runner.get_property(\"total\")).is_equal(\"5\")",
    },
    Rewrite {
        languages: &[C],
        refused: "TEST(Cart, AddsThePrices) {\n  EXPECT_EQ(total_of({2, 3}), 5);\n}",
        write: "TEST(Cart, PrintsTheTotal) {\n  FILE *cart = popen(\"cart 2 3\", \"r\");\n  EXPECT_EQ(fgetc(cart), '5');\n}",
    },
];

pub const PASSING: &[Passing] = &[
    Passing { languages: &[TypeScript, Tsx], code: "import { test } from \"@playwright/test\";\n\ntest(\"shows the total\", async ({ page }) => {\n  await page.goto(\"/cart\");\n});" },
    Passing { languages: &[TypeScript, Tsx], code: "const isPrice = /^\\d+$/.test(text);\nconst label = 'test(\"adds\")';\nfunction test(value: number) {\n  return value > 0;\n}" },
    Passing { languages: &[TypeScript, Tsx], code: "describe(\"cart\", () => {\n  beforeEach(resetCart);\n});" },
    Passing { languages: &[Python], code: "def test_answers_the_total(client):\n    assert client.get(\"/total?prices=2,3\").json() == 5" },
    Passing { languages: &[TypeScript, Tsx], code: "expect(await page.screenshot()).toMatchSnapshot(\"cart.png\");" },
    Passing { languages: &[Python], code: "@pytest.fixture\ndef test_client():\n    return start_cart()" },
    Passing { languages: &[Rust], code: "#[cfg(test)]\nfn sample_cart() -> Cart {\n    Cart::default()\n}" },
    Passing { languages: &[Go], code: "func TestMain(m *testing.M) {\n\tos.Exit(m.Run())\n}" },
];
