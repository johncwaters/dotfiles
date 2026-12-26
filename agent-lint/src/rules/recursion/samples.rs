use crate::language::Language::{Dart, Go, Python, Rust, Tsx, TypeScript};
use crate::rule::{Passing, Rewrite};

pub const REWRITES: &[Rewrite] = &[
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "function namesIn(folder) {\n  return [folder.name, ...folder.folders.flatMap(namesIn)];\n}",
        write: "function namesIn(folder) {\n  const names = [];\n  const waiting = [folder];\n  while (waiting.length > 0) {\n    const current = waiting.pop();\n    names.push(current.name);\n    waiting.push(...current.folders);\n  }\n  return names;\n}",
    },
    Rewrite {
        languages: &[Rust],
        refused: "fn count(folder: &Folder) -> usize {\n    1 + folder.folders.iter().map(count).sum::<usize>()\n}",
        write: "fn count(folder: &Folder) -> usize {\n    let mut waiting = vec![folder];\n    let mut folder_count = 0;\n    while let Some(current) = waiting.pop() {\n        folder_count += 1;\n        waiting.extend(&current.folders);\n    }\n    folder_count\n}",
    },
    Rewrite {
        languages: &[Go],
        refused: "package deck\n\nfunc count(folder *Folder) int {\n\ttotal := 1\n\tfor _, inner := range folder.Folders {\n\t\ttotal += count(inner)\n\t}\n\treturn total\n}",
        write: "package deck\n\nfunc count(folder *Folder) int {\n\ttotal := 0\n\twaiting := []*Folder{folder}\n\tfor len(waiting) > 0 {\n\t\tcurrent := waiting[len(waiting)-1]\n\t\twaiting = append(waiting[:len(waiting)-1], current.Folders...)\n\t\ttotal++\n\t}\n\treturn total\n}",
    },
    Rewrite {
        languages: &[Python],
        refused: "def count(folder: Folder) -> int:\n    return 1 + sum(count(inner) for inner in folder.folders)",
        write: "def count(folder: Folder) -> int:\n    waiting = [folder]\n    folder_count = 0\n    while waiting:\n        folder_count += 1\n        waiting.extend(waiting.pop().folders)\n    return folder_count",
    },
    Rewrite {
        languages: &[Dart],
        refused: "int count(Folder folder) {\n  return 1 + folder.folders.map(count).sum;\n}",
        write: "int count(Folder folder) {\n  final waiting = [folder];\n  var folderCount = 0;\n  while (waiting.isNotEmpty) {\n    waiting.addAll(waiting.removeLast().folders);\n    folderCount += 1;\n  }\n  return folderCount;\n}",
    },
];

pub const PASSING: &[Passing] = &[
    Passing { languages: &[TypeScript, Tsx], code: "function poll() {\n  setTimeout(() => poll(), delayMs);\n}" },
    Passing { languages: &[TypeScript, Tsx], code: "class Deck {\n  close() {\n    this.port.close();\n  }\n}" },
    Passing { languages: &[Rust], code: "impl Deck {\n    fn close(&self) {\n        self.port.close();\n    }\n}" },
    Passing { languages: &[Rust], code: "fn listen(port: Port) {\n    spawn(async move { listen(port) });\n}" },
    Passing { languages: &[Python], code: "class Deck:\n    def close(self) -> None:\n        self.port.close()" },
    Passing { languages: &[Go], code: "package deck\n\nfunc (deck *Deck) Close() {\n\tdeck.port.Close()\n\tgo deck.Close()\n}" },
    Passing { languages: &[Dart], code: "Future<void> poll() async {\n  await port.next();\n  poll();\n}" },
    Passing { languages: &[Dart], code: "class Deck {\n  void close() => port.close();\n}" },
];
