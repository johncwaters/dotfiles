use crate::language::file_name_of;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};

const CRATE_ROOTS: [&str; 2] = ["lib.rs", "main.rs"];
const MAX_CANDIDATES: usize = 16;
const MAX_SAME_NAMED: usize = 200;

type Key<'source> = (usize, Option<OwnerName<'source>>, &'source str);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct OwnerName<'source> {
    is_trait: bool,
    name: &'source str,
}

#[derive(Clone, Copy)]
pub struct Owner<'source> {
    module: usize,
    named: OwnerName<'source>,
    type_text: Option<&'source str>,
    trait_text: Option<&'source str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Function<'source> {
    id: usize,
    owner_name: &'source str,
    trait_text: Option<&'source str>,
    type_text: Option<&'source str>,
}

#[derive(Default)]
pub struct DeclaredNames<'source> {
    crate_modules: Vec<String>,
    local_types: HashSet<&'source str>,
    modules: HashMap<(usize, &'source str), Vec<usize>>,
    parent_by_module: HashMap<usize, usize>,
    functions: HashMap<Key<'source>, Vec<Function<'source>>>,
    names_by_scope: HashMap<usize, Vec<&'source str>>,
    name_by_function: HashMap<usize, &'source str>,
}

pub struct CalledPath<'source> {
    pub segments: Vec<&'source str>,
    pub function_name: &'source str,
    pub is_called_on_self: bool,
}

pub struct CallSite<'source> {
    pub caller: usize,
    pub module: usize,
    pub owner: Option<Owner<'source>>,
}

pub fn without_generics(type_text: &str) -> &str {
    let named = type_text.find('<').filter(|_| type_text.ends_with('>')).map_or(type_text, |opening| type_text[..opening].trim_end_matches("::"));
    named.trim()
}

fn last_segment(path: &str) -> &str {
    let named = without_generics(path);
    named.rsplit("::").next().unwrap_or(named)
}

fn crate_modules_of(file_path: &str) -> Vec<String> {
    let Some((_, in_source)) = file_path.rsplit_once("src/") else {
        return Vec::new();
    };
    let is_root = CRATE_ROOTS.contains(&in_source) || in_source.starts_with("bin/");
    let file_name = file_name_of(in_source);
    let folders = in_source.strip_suffix(file_name).unwrap_or_default().split('/').filter(|folder| !folder.is_empty());
    let module_names = folders.chain([file_name.trim_end_matches(".rs")]).filter(|name| !is_root && *name != "mod");
    module_names.map(str::to_owned).collect()
}

impl<'source> Owner<'source> {
    pub fn name(&self) -> &'source str {
        self.named.name
    }

    pub fn of(place: Place<'source>, module: usize) -> Option<Self> {
        match place.kind() {
            "trait_item" => {
                let name = place.field("name")?.text();
                Some(Self { module, named: OwnerName { is_trait: true, name }, type_text: None, trait_text: Some(name) })
            }
            "impl_item" => {
                let type_text = place.field("type")?.text();
                let named = OwnerName { is_trait: false, name: without_generics(type_text) };
                Some(Self { module, named, type_text: Some(type_text), trait_text: place.field("trait").map(Place::text) })
            }
            _ => None,
        }
    }
}

struct OpenScope {
    id: usize,
    end: usize,
    is_module: bool,
}

fn is_external(signature: Place) -> bool {
    signature.parent().and_then(Place::parent).is_some_and(|holder| holder.kind() == "foreign_mod_item")
}

impl<'source> DeclaredNames<'source> {
    pub fn of(tree: &'source SyntaxTree<'source>) -> Self {
        let mut declared = Self { crate_modules: crate_modules_of(tree.file_path()), ..Self::default() };
        let mut open_scopes: Vec<OpenScope> = Vec::new();
        let mut open_modules = vec![0];
        for place in tree.places() {
            while let Some(ended) = open_scopes.pop_if(|scope| scope.end <= place.start()) {
                open_modules.truncate(open_modules.len() - usize::from(ended.is_module));
            }
            let module = open_modules.last().copied().unwrap_or_default();
            declared.record(place, module, open_scopes.last().map_or(0, |scope| scope.id));
            let is_module = place.kind() == "mod_item";
            if is_module || place.kind() == "block" {
                open_scopes.push(OpenScope { id: place.id(), end: place.range().end, is_module });
            }
            if is_module {
                open_modules.push(place.id());
            }
        }
        declared
    }

    fn record(&mut self, place: Place<'source>, module: usize, scope: usize) {
        let Some(name) = place.field("name").map(Place::text) else {
            return;
        };
        match place.kind() {
            "struct_item" | "enum_item" | "union_item" => {
                self.local_types.insert(name);
            }
            "mod_item" => {
                self.modules.entry((module, name)).or_default().push(place.id());
                self.parent_by_module.insert(place.id(), module);
            }
            "function_item" => self.record_function(place, name, (module, scope)),
            "function_signature_item" if is_external(place) => self.record_function(place, name, (module, scope)),
            _ => {}
        }
    }

    fn record_function(&mut self, function: Place<'source>, name: &'source str, (module, scope): (usize, usize)) {
        self.name_by_function.insert(function.id(), name);
        let holder = function.parent().and_then(Place::parent).filter(|_| function.kind() == "function_item");
        let Some(owner) = holder.and_then(|held| Owner::of(held, module)) else {
            self.functions.entry((scope, None, name)).or_default().push(Function { id: function.id(), owner_name: "", trait_text: None, type_text: None });
            self.names_by_scope.entry(scope).or_default().push(name);
            return;
        };
        let trait_text = owner.trait_text.filter(|_| !owner.named.is_trait);
        let declared = Function { id: function.id(), owner_name: owner.named.name, trait_text, type_text: owner.type_text };
        self.functions.entry((module, Some(owner.named), name)).or_default().push(declared);
    }

    pub fn name_of(&self, function: usize) -> Option<&'source str> {
        self.name_by_function.get(&function).copied()
    }

    pub fn names_in_scope(&self, scope: usize) -> Vec<&'source str> {
        self.names_by_scope.get(&scope).cloned().unwrap_or_default()
    }

    fn may_hide_own_method(&self, function: &Function) -> bool {
        function.trait_text.is_some() && !self.local_types.contains(function.owner_name)
    }

    fn targets_among(&self, candidates: &[Function<'source>], caller: usize, trait_text: Option<&str>) -> Vec<usize> {
        let exact: Vec<&Function> = candidates.iter().filter(|candidate| candidate.trait_text == trait_text).collect();
        let is_last_segment = |candidate: &&Function| trait_text.is_none_or(|wanted| candidate.trait_text.is_some_and(|known| last_segment(known) == last_segment(wanted)));
        let of_trait = if exact.is_empty() { candidates.iter().filter(is_last_segment).collect() } else { exact };
        let implementations: HashSet<(Option<&str>, Option<&str>)> = of_trait.iter().map(|candidate| (candidate.trait_text, candidate.type_text)).collect();
        let is_hidden = trait_text.is_none() && of_trait.iter().any(|candidate| self.may_hide_own_method(candidate));
        if implementations.len() > 1 || is_hidden || of_trait.len() > MAX_CANDIDATES {
            return Vec::new();
        }
        let targets: Vec<usize> = of_trait.iter().map(|candidate| candidate.id).collect();
        if targets.contains(&caller) { vec![caller] } else { targets }
    }

    fn functions_at(&self, key: &Key<'source>) -> &[Function<'source>] {
        self.functions.get(key).filter(|same_named| same_named.len() <= MAX_SAME_NAMED).map(Vec::as_slice).unwrap_or_default()
    }

    pub fn free_targets(&self, scope: usize, name: &'source str, caller: usize) -> Vec<usize> {
        self.targets_among(self.functions_at(&(scope, None, name)), caller, None)
    }

    pub fn own_targets(&self, name: &'source str, site: &CallSite<'source>, trait_text: Option<&str>) -> Vec<usize> {
        let Some(owner) = site.owner else {
            return Vec::new();
        };
        if owner.named.is_trait && trait_text.is_some_and(|wanted| last_segment(wanted) != owner.named.name) {
            return Vec::new();
        }
        let candidates = self.functions_at(&(owner.module, Some(owner.named), name));
        let of_same_type: Vec<Function> = candidates.iter().filter(|candidate| candidate.type_text == owner.type_text).copied().collect();
        let likeliest = if of_same_type.is_empty() { candidates } else { &of_same_type };
        self.targets_among(likeliest, site.caller, trait_text.filter(|_| !owner.named.is_trait))
    }

    fn starting_modules<'path>(&self, segments: &'path [&'source str], module: usize) -> (Vec<usize>, &'path [&'source str]) {
        if segments.first() == Some(&"crate") {
            let left = segments[1..].get(self.crate_modules.len()..);
            let is_in_this_file = self.crate_modules.iter().zip(&segments[1..]).all(|(module_name, segment)| module_name == segment);
            return left.filter(|_| is_in_this_file).map_or((Vec::new(), &[]), |names| (vec![0], names));
        }
        let first_named = segments.iter().position(|segment| !["self", "super"].contains(segment)).unwrap_or(segments.len());
        let mut climbs = segments[..first_named].iter().filter(|segment| **segment == "super");
        let start = climbs.try_fold(module, |from, _| self.parent_by_module.get(&from).copied());
        (start.into_iter().collect(), &segments[first_named..])
    }

    pub fn path_targets(&self, called: &CalledPath<'source>, site: &CallSite<'source>) -> Vec<usize> {
        if called.segments == ["Self"] {
            return self.own_targets(called.function_name, site, None);
        }
        let own_trait = site.owner.and_then(|owner| owner.trait_text).map(last_segment);
        if called.is_called_on_self && own_trait.is_some() && called.segments.last().copied() == own_trait {
            return self.own_targets(called.function_name, site, Some(&called.segments.join("::")));
        }
        let (mut modules, segments_left) = self.starting_modules(&called.segments, site.module);
        for (index, segment) in segments_left.iter().enumerate() {
            let inner: Vec<usize> = modules.iter().filter_map(|module| self.modules.get(&(*module, *segment))).flatten().take(MAX_CANDIDATES).copied().collect();
            if inner.is_empty() {
                let owner = Some(OwnerName { is_trait: false, name: segment });
                let is_type = index + 1 == segments_left.len();
                modules.retain(|_| is_type);
                return self.targets_in(&modules, owner, called.function_name, site.caller);
            }
            modules = inner;
        }
        self.targets_in(&modules, None, called.function_name, site.caller)
    }

    fn targets_in(&self, modules: &[usize], owner: Option<OwnerName<'source>>, name: &'source str, caller: usize) -> Vec<usize> {
        let candidates: Vec<Function> = modules.iter().flat_map(|module| self.functions_at(&(*module, owner, name))).take(MAX_CANDIDATES + 1).copied().collect();
        self.targets_among(&candidates, caller, None)
    }
}
