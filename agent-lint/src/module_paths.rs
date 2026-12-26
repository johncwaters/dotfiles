use oxc_resolver::{ResolveOptions, Resolver, TsconfigDiscovery};

const EXTENSIONS: [&str; 9] = [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".json"];
const SOURCES_BY_WRITTEN_EXTENSION: [(&str, &[&str]); 4] = [(".js", &[".ts", ".tsx", ".js"]), (".jsx", &[".tsx", ".jsx"]), (".mjs", &[".mts", ".mjs"]), (".cjs", &[".cts", ".cjs"])];

fn owned(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| (*text).to_owned()).collect()
}

pub fn script_resolver() -> Resolver {
    Resolver::new(ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        extensions: owned(&EXTENSIONS),
        extension_alias: SOURCES_BY_WRITTEN_EXTENSION.iter().map(|(written, sources)| ((*written).to_owned(), owned(sources))).collect(),
        condition_names: owned(&["import", "module", "default"]),
        main_fields: owned(&["module", "main"]),
        ..ResolveOptions::default()
    })
}
