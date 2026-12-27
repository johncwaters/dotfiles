use crate::language::Language::{
    C, CSharp, Css, Dart, GdScript, Go, Groovy, HashText, Java, Kotlin, NestedCss, Perl, Php, Python, Ruby, Rust, Scala, Shell, SlashText, Swift, Terraform, Tsx, TypeScript,
};
use crate::rule::{Passing, Rewrite};

pub const REWRITES: &[Rewrite] = &[
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "try {\n  save(invoice);\n} catch {}",
        write: "try {\n  save(invoice);\n} catch (error) {\n  throw new Error(`could not save ${invoice.id}`, { cause: error });\n}",
    },
    Rewrite { languages: &[Python], refused: "total = add(price)  # type: ignore[arg-type]", write: "total = add(Decimal(price))" },
    Rewrite { languages: &[Rust], refused: "#[allow(dead_code)]\nfn total() -> u32 {\n    0\n}", write: "pub fn total() -> u32 {\n    0\n}" },
    Rewrite {
        languages: &[Go],
        refused: "package price\n\nfunc save(invoice Invoice) {\n\tstore(invoice) //nolint:errcheck\n}",
        write: "package price\n\nfunc save(invoice Invoice) error {\n\treturn store(invoice)\n}",
    },
    Rewrite { languages: &[Java, Scala, Groovy, SlashText], refused: "@SuppressWarnings(\"unchecked\")\nlist = rows;", write: "list = rowsOf(source);" },
    Rewrite { languages: &[TypeScript, Tsx], refused: "/* v8 ignore next */\nexport const total = 0;", write: "export const total = 0;" },
    Rewrite { languages: &[Kotlin], refused: "try { save(invoice) } catch (error: IOException) { }", write: "try { save(invoice) } catch (error: IOException) { report(error) }" },
    Rewrite { languages: &[Kotlin], refused: "// ktlint-disable no-wildcard-imports\nimport java.io.*", write: "import java.io.File" },
    Rewrite { languages: &[Swift], refused: "do { try save(invoice) } catch { }", write: "do { try save(invoice) } catch { report(error) }" },
    Rewrite { languages: &[Swift], refused: "// swiftlint:disable:next force_cast\nlet card = raw as! Card", write: "guard let card = raw as? Card else { return }" },
    Rewrite { languages: &[Dart], refused: "try {\n  save(invoice);\n} on IOException {}", write: "try {\n  save(invoice);\n} on IOException catch (error) {\n  report(error);\n}" },
    Rewrite { languages: &[CSharp], refused: "#pragma warning disable CS8602\nSave(invoice.Buyer.Name);", write: "if (invoice.Buyer is { } buyer) Save(buyer.Name);" },
    Rewrite { languages: &[CSharp], refused: "[assembly: SuppressMessage(\"Design\", \"CA1000\")]\npublic class Deck {}", write: "public class Deck {}" },
    Rewrite { languages: &[C], refused: "strcpy(name, source); // NOLINT\n// nolint", write: "snprintf(name, sizeof name, \"%s\", source);" },
    Rewrite { languages: &[Php], refused: "<?php\n// @SuppressWarnings(PHPMD.UnusedLocalVariable)\n$total = 0;", write: "<?php\nreturn totalOf($rows);" },
    Rewrite { languages: &[Php], refused: "<?php\n// phpcs:ignoreFile\n$total = 0;", write: "<?php\nreturn totalOf($rows);" },
    Rewrite { languages: &[Php], refused: "<?php\n/** @phpstan-ignore-next-line */\n$total = 0;", write: "<?php\nreturn totalOf($rows);" },
    Rewrite { languages: &[Php], refused: "<?php\n/** @psalm-suppress InvalidArgument */\n$total = 0;", write: "<?php\nreturn totalOf($rows);" },
    Rewrite { languages: &[GdScript], refused: "var total = add(price) # type: ignore", write: "var total: int = add(int(price))" },
    Rewrite { languages: &[Shell, HashText, Perl, Terraform], refused: "# shellcheck disable=SC2086\nrm $files", write: "rm \"${files[@]}\"" },
    Rewrite { languages: &[Ruby], refused: "save(invoice) # rubocop:disable Style/RescueModifier", write: "save(invoice)" },
    Rewrite { languages: &[Css, NestedCss], refused: "/* biome-ignore lint/suspicious/noDuplicateProperties: later */\na { color: red; }", write: "a { color: red; }" },
];

pub const PASSING: &[Passing] = &[
    Passing { languages: &[TypeScript, Tsx], code: "const banner = '// @ts-ignore';\nsave().catch(report);\nload().catch(() => null);" },
    Passing { languages: &[TypeScript, Tsx], code: "class Fake {\n  then() {}\n  catch() {}\n}" },
    Passing { languages: &[TypeScript, Tsx], code: "export const handlers = [SuppressMessage];" },
    Passing { languages: &[Rust], code: "#![forbid(unsafe_code)]\n#[must_use]\nfn total() -> u32 {\n    0\n}" },
];
