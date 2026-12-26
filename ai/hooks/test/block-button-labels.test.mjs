import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { runGrowthRule } from "./harness.mjs";

function writePayload(extension, content) {
  return { tool_name: "Write", tool_input: { file_path: `/nonexistent/form${extension}`, content } };
}

function decisionFor(payload) {
  const hookProcess = runGrowthRule("ERROR: constant-button-labels", payload);
  return hookProcess.stdout === "" ? "allow" : JSON.parse(hookProcess.stdout).hookSpecificOutput.permissionDecision;
}

test("a button whose label carries state is denied in every markup flavor", () => {
  const statefulButtons = [
    [".tsx", '<button disabled={isSaving}>{isSaving ? "Saving..." : "Save"}</button>'],
    [".tsx", "<Button onClick={commit}>Analyzing…</Button>"],
    [".jsx", "<LemonButton>{isOpen ? 'Hide' : 'Run'}</LemonButton>"],
    [".tsx", "<button>List {cards.length} cards</button>"],
    [".tsx", "<Button>Open {selectedCount}</Button>"],
    [".tsx", "<button type=\"submit\">\n  <Spinner size=\"sm\" />\n  Commit\n</button>"],
    [".html", '<button class="btn"><svg class="animate-spin"></svg>Commit</button>'],
    [".vue", "<button @click=\"save\">{{ saving ? 'Saving' : 'Save' }}</button>"],
    [".svelte", "<div role=\"button\" on:click={run}>{done ? 'Run again' : 'Run'}</div>"],
    [".tsx", "<LemonButton icon={<Spinner />}>Save</LemonButton>"],
    [".tsx", "<LemonButton disabled={count < 1} onClick={() => save()}>Saving...</LemonButton>"],
    [".vue", "<el-button :loading=\"saving\">Saving...</el-button>"],
    [".vue", "<v-btn><v-progress-circular indeterminate />Save</v-btn>"],
    [".tsx", "<Button label={isSaving ? \"Saving...\" : \"Save\"} />"],
    [".tsx", "<button disabled={isSaving}>{isSaving && icons.spinner}Save</button>"],
    [".tsx", "<Table<Row> columns={[{ render: () => <Button>Saving...</Button> }]} />"],
    [".html", "<script>\napp.innerHTML = `<button>${isSaving ? 'Saving...' : 'Save'}</button>`;\n</script>"],
    [".html", "<!-- @generated -->\n<button>Saving...</button>"],
    [".tsx", `<button><svg><path d="${"M0 0 ".repeat(600)}" /></svg>Uploading...</button>`],
  ];
  for (const [extension, markup] of statefulButtons) assert.equal(decisionFor(writePayload(extension, markup)), "deny", markup);
});

test("constant labels, status beside the button, and non-markup files pass", () => {
  const passingWrites = [
    [".tsx", "<button disabled={isSaving}>Save</button>{isSaving && <Spinner />}"],
    [".tsx", "<Button onClick={commit}>Commit</Button><span>{cards.length} cards</span>"],
    [".tsx", "<button aria-expanded={isOpen}>Details</button>"],
    [".tsx", "<button>Save as…</button>"],
    [".tsx", "<Button icon={<IconPlus />}>Add card</Button>"],
    [".tsx", "<OSButton onClick={() => goToPage(page)} className={page === currentPage ? 'font-bold' : ''}>{page + 1}</OSButton>"],
    [".tsx", "<button disabled={items.length === 0}>Export</button>"],
    [".tsx", "<button><Icon className={isOpen ? 'rotate-90' : ''} />Details</button>"],
    [".tsx", "const ordered = sortBy<Item>(items, 'name'); const ok = a < b && c > d;"],
    [".ts", 'const label = "<button>Saving...</button>";'],
    [".md", "<button>Loading...</button>"],
  ];
  for (const [extension, markup] of passingWrites) {
    assert.equal(decisionFor(writePayload(extension, markup)), "allow", markup);
  }
});

test("an ampersand the grammar cannot read turns no quoted button into a shown one", () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "button-labels-"));
  const filePath = path.join(folder, "Terms.test.tsx");
  fs.writeFileSync(filePath, "const sample = '<button>Saving...</button>';\nconst footer = <p>Terms</p>;\n");
  const decision = decisionFor({ tool_name: "Edit", tool_input: { file_path: filePath, old_string: "<p>Terms</p>", new_string: "<p>Terms & Conditions</p>" } });
  fs.rmSync(folder, { recursive: true, force: true });
  assert.equal(decision, "allow");
});

test("a large file of role=button attributes scans in linear time", () => {
  const manyRoleAttributes = "<a" + ' role="button"'.repeat(200000) + ">Open</a>";
  const startedAt = Date.now();
  assert.equal(decisionFor(writePayload(".html", manyRoleAttributes)), "allow");
  assert.ok(Date.now() - startedAt < 5000, `took ${Date.now() - startedAt} ms`);
});

test("an edit to a file with an existing stateful button passes when it adds none", () => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "block-button-labels-"));
  const filePath = path.join(directory, "form.tsx");
  fs.writeFileSync(filePath, '<button>{isSaving ? "Saving" : "Save"}</button>\nconst greeting = "hi";\n');
  const editPayload = (newString) => ({ tool_name: "Edit", tool_input: { file_path: filePath, old_string: 'const greeting = "hi";', new_string: newString } });
  assert.equal(decisionFor(editPayload('const greeting = "hello";')), "allow");
  assert.equal(decisionFor(editPayload("<Button>Uploading...</Button>")), "deny");
  fs.rmSync(directory, { recursive: true, force: true });
});
