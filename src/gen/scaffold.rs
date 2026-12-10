use crate::ir::ApiSpec;
use heck::{ToSnakeCase, ToUpperCamelCase};

/// Generate all scaffold/boilerplate files for the MCP server project.
///
/// Returns a list of `(relative_path, content)` pairs. The caller writes
/// each pair to `output_dir / relative_path`.
///
/// Generated files:
/// - `Cargo.toml` -- dependencies (rmcp, reqwest, schemars, clap, serde, tokio, etc.)
/// - `src/main.rs` -- dual-mode entry point (CLI + MCP server)
/// - `src/error.rs` -- thiserror enum
/// - `src/config.rs` -- shikumi-style config loading with `{APP}_CONFIG` env
/// - `src/auth.rs` -- API key resolution (env > file > deprecated flag) into `Arc<Secret>`
/// - `src/api/mod.rs` -- module declaration
/// - `flake.nix` -- substrate pattern with `crateOverrides` for rmcp
/// - `module/default.nix` -- home-manager module with `mkMcpOptions`
/// - `.gitignore`
#[must_use]
pub fn generate_scaffold(spec: &ApiSpec) -> Vec<(String, String)> {
    let mut files = Vec::with_capacity(10);

    files.push(("Cargo.toml".into(), generate_cargo_toml(spec)));
    files.push(("src/main.rs".into(), generate_main_rs(spec)));
    files.push(("src/error.rs".into(), generate_error_rs(spec)));
    files.push(("src/config.rs".into(), generate_config_rs(spec)));
    files.push(("src/auth.rs".into(), generate_auth_rs(spec)));
    files.push(("src/api/mod.rs".into(), generate_api_mod_rs()));
    files.push(("flake.nix".into(), generate_flake_nix(spec)));
    files.push(("module/default.nix".into(), generate_module_nix(spec)));
    files.push((".gitignore".into(), generate_gitignore()));

    files
}

fn generate_cargo_toml(spec: &ApiSpec) -> String {
    let name = spec.name.to_snake_case();
    let default_description = format!("Rust CLI + MCP server for {}", spec.name);
    let description = spec.description.as_deref().unwrap_or(&default_description);
    let version = crate_version(&spec.version);

    format!(
        r#"[package]
name = "{name}"
version = "{version}"
edition = "2024"
rust-version = "1.89.0"
description = "{description}"
license = "MIT"

[[bin]]
name = "{name}"
path = "src/main.rs"

[dependencies]
anyhow = "1"
clap = {{ version = "4", features = ["derive"] }}
cofre-secret = "0.1"
heck = "0.5"
kotae = "0.1"
okiba = "0.2"
reqwest = {{ version = "0.12", features = ["json", "rustls-tls"], default-features = false }}
rmcp = {{ version = "0.15", features = ["server", "transport-io"] }}
schemars = "0.8"
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
serde_yaml_ng = "0.10"
thiserror = "2"
tokio = {{ version = "1", features = ["macros", "rt-multi-thread"] }}
tracing = "0.1"
tracing-subscriber = {{ version = "0.3", features = ["env-filter", "json"] }}
urlencoding = "2"

[profile.release]
codegen-units = 1
lto = true
opt-level = "z"
strip = true

[lints.clippy]
pedantic = "warn"
"#
    )
}

fn crate_version(version: &str) -> String {
    let parts: Vec<&str> = version.split('.').collect();
    let numeric = parts
        .iter()
        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if numeric && parts.len() < 3 {
        let mut padded = parts;
        padded.resize(3, "0");
        padded.join(".")
    } else {
        version.to_string()
    }
}

fn generate_main_rs(spec: &ApiSpec) -> String {
    let name = spec.name.to_snake_case();
    let env_var = format!("{}_API_KEY", name.to_uppercase());
    let config_type = format!("{}Config", spec.name.to_upper_camel_case());
    let default_description = format!("{name} CLI + MCP server");
    let description = spec.description.as_deref().unwrap_or(&default_description);

    format!(
        r#"use clap::Parser;
use std::process::ExitCode;

mod api;
mod auth;
mod client;
mod config;
mod error;
mod format;
mod mcp;

use config::{config_type};

#[derive(Parser)]
#[command(name = "{name}", about = "{description}")]
struct Cli {{
    /// Run in MCP server mode (default when no subcommand given)
    #[command(subcommand)]
    command: Option<Command>,

    /// DEPRECATED and NOT READ: set {env_var} or write the key to the
    /// configured api_key_file (mode 0600). Kept so existing invocations parse.
    #[arg(long)]
    api_key: Option<String>,

    /// API base URL (overrides config)
    #[arg(long)]
    api_url: Option<String>,
}}

#[derive(clap::Subcommand)]
enum Command {{
    /// Run the MCP server on stdio
    Serve,
}}

#[tokio::main]
async fn main() -> ExitCode {{
    let cli = Cli::parse();

    // No subcommand or explicit serve -> MCP server mode (stdio)
    match cli.command {{
        None | Some(Command::Serve) => {{
            init_tracing(true);
            warn_on_argv_api_key(cli.api_key.as_deref());
            if let Err(e) = mcp::run().await {{
                eprintln!("MCP server error: {{e}}");
                return ExitCode::FAILURE;
            }}
            ExitCode::SUCCESS
        }}
    }}
}}

fn warn_on_argv_api_key(api_key: Option<&str>) {{
    if api_key.is_some() {{
        tracing::warn!(
            "--api-key is deprecated and is NOT read: a credential on the command \
             line is visible in the process table to every local user and is \
             written to shell history. Set {env_var}, or write the key \
             to the configured api_key_file (default \
             ~/.config/{name}/api-key, mode 0600)."
        );
    }}
}}

fn init_tracing(json: bool) {{
    use tracing_subscriber::{{EnvFilter, fmt}};

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    if json {{
        fmt().json().with_env_filter(filter).with_writer(std::io::stderr).init();
    }} else {{
        fmt().with_env_filter(filter).init();
    }}
}}
"#,
    )
}

fn generate_error_rs(spec: &ApiSpec) -> String {
    let error_name = format!("{}Error", spec.name.to_upper_camel_case());
    let env_var = format!("{}_API_KEY", spec.name.to_snake_case().to_uppercase());

    format!(
        r#"use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum {error_name} {{
    #[error("HTTP request failed: {{0}}")]
    Request(#[from] reqwest::Error),

    #[error("API returned {{status}}: {{body}}")]
    Api {{ status: u16, body: String }},

    #[error("JSON parse error: {{0}}")]
    Json(#[from] serde_json::Error),

    #[error("API key not found -- set {env_var}, or create {{path}} (mode 0600)")]
    NoApiKey {{ path: PathBuf }},
}}

pub type Result<T> = std::result::Result<T, {error_name}>;
"#
    )
}

fn generate_config_rs(spec: &ApiSpec) -> String {
    let config_type = format!("{}Config", spec.name.to_upper_camel_case());
    let app_name = spec.name.to_snake_case();
    let app_upper = app_name.to_uppercase();
    let base_url = spec
        .base_url
        .as_deref()
        .unwrap_or("https://api.example.com");

    format!(
        r#"use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct {config_type} {{
    pub api_url: String,
    pub api_key_file: PathBuf,
}}

impl Default for {config_type} {{
    fn default() -> Self {{
        Self {{
            api_url: "{base_url}".into(),
            // okiba resolves $XDG_CONFIG_HOME then ~/.config, and IGNORES a
            // relative override per spec rather than joining it. This used to
            // be PathBuf::from($HOME) with a "/tmp" fallback, so an empty or
            // relative HOME put the API KEY FILE in the process's cwd.
            api_key_file: okiba::Okiba::for_app("{app_name}").path(
                okiba::Tier::Config,
                "api-key",
            ),
        }}
    }}
}}

impl {config_type} {{
    pub fn load() -> Self {{
        // Priority:
        // 1. {app_upper}_CONFIG env (set by Nix HM module for MCP server context)
        // 2. XDG_CONFIG_HOME/{app_name}/{app_name}.yaml
        // 3. ~/.config/{app_name}/{app_name}.yaml
        // 4. Defaults

        // Every candidate is ABSOLUTE or it is not a candidate. All three arms
        // used to take their variable verbatim, so a relative $XDG_CONFIG_HOME
        // or $HOME made a candidate resolve against the cwd — a server started
        // inside a repo could load configuration out of that repo.
        let candidates: Vec<PathBuf> = [
            // Nix module sets this for MCP server processes that lack user env
            std::env::var("{app_upper}_CONFIG")
                .ok()
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
            // One okiba call for what were two arms: $XDG_CONFIG_HOME then
            // ~/.config, same resulting path, absolute by construction.
            Some(okiba::Okiba::for_app("{app_name}").path(
                okiba::Tier::Config,
                "{app_name}.yaml",
            )),
        ]
        .into_iter()
        .flatten()
        .collect();

        for candidate in &candidates {{
            if candidate.exists() {{
                if let Ok(content) = std::fs::read_to_string(candidate) {{
                    match serde_yaml_ng::from_str::<Self>(&content) {{
                        Ok(config) => return config,
                        Err(e) => {{
                            tracing::warn!("failed to parse {{}}: {{e}}", candidate.display());
                        }}
                    }}
                }}
            }}
        }}

        Self::default()
    }}
}}
"#
    )
}

fn generate_auth_rs(spec: &ApiSpec) -> String {
    let pascal = spec.name.to_upper_camel_case();
    let config_type = format!("{pascal}Config");
    let error_name = format!("{pascal}Error");
    let client_type = format!("{pascal}Client");
    let app_name = spec.name.to_snake_case();
    let env_var = format!("{}_API_KEY", app_name.to_uppercase());

    format!(
        r#"use crate::config::{config_type};
use crate::error::{{{error_name}, Result}};
use cofre_secret::Secret;
use std::path::PathBuf;
use std::sync::Arc;

pub const API_KEY_ENV: &str = "{env_var}";

/// Resolve the API key from (in priority order):
/// 1. The `{env_var}` environment variable
/// 2. Contents of the configured `api_key_file` (mode 0600)
/// 3. The deprecated `--api-key` flag value, if a caller passes one
pub fn resolve_api_key(explicit: Option<&str>, config: &{config_type}) -> Result<Arc<Secret>> {{
    if let Ok(key) = Secret::from_env(API_KEY_ENV) {{
        return Ok(Arc::new(key));
    }}

    let path = expand_tilde(&config.api_key_file);

    if let Ok(content) = std::fs::read_to_string(&path) {{
        let key = content.trim();
        if !key.is_empty() {{
            return wrap(key, path);
        }}
    }}

    if let Some(key) = explicit.filter(|k| !k.is_empty()) {{
        return wrap(key, path);
    }}

    Err({error_name}::NoApiKey {{ path }})
}}

fn wrap(key: &str, path: PathBuf) -> Result<Arc<Secret>> {{
    Secret::new(key)
        .map(Arc::new)
        .map_err(|_| {error_name}::NoApiKey {{ path }})
}}

fn expand_tilde(path: &PathBuf) -> PathBuf {{
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix("~/") {{
        if let Ok(home) = std::env::var("HOME") {{
            return PathBuf::from(home).join(rest);
        }}
    }}
    path.clone()
}}

#[cfg(test)]
mod tests {{
    use super::*;
    use crate::client::{client_type};

    fn config_at(key_file: PathBuf) -> {config_type} {{
        {config_type} {{
            api_url: "https://example.invalid".into(),
            api_key_file: key_file,
        }}
    }}

    #[test]
    fn env_then_file_then_flag() {{
        let dir = std::env::temp_dir().join(format!("{app_name}_auth_test_{{}}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let key_file = dir.join("api-key");
        std::fs::write(&key_file, "from-file\n").unwrap();
        let config = config_at(key_file.clone());

        unsafe {{ std::env::set_var(API_KEY_ENV, "from-env") }};
        let resolved = resolve_api_key(Some("from-argv"), &config).unwrap();
        assert_eq!(resolved.expose(), "from-env");
        let resolved = resolve_api_key(None, &config).unwrap();
        assert_eq!(resolved.expose(), "from-env");

        unsafe {{ std::env::remove_var(API_KEY_ENV) }};
        let resolved = resolve_api_key(Some("from-argv"), &config).unwrap();
        assert_eq!(resolved.expose(), "from-file");

        std::fs::remove_file(&key_file).unwrap();
        let resolved = resolve_api_key(Some("from-argv"), &config).unwrap();
        assert_eq!(resolved.expose(), "from-argv");

        let err = resolve_api_key(None, &config).unwrap_err().to_string();
        assert!(!err.contains("--api-key"), "{{err}}");
        assert!(err.contains(API_KEY_ENV), "{{err}}");

        std::fs::remove_dir_all(&dir).ok();
    }}

    #[test]
    fn client_debug_never_shows_the_key() {{
        let key = Arc::new(Secret::new("sk-debug-probe").unwrap());
        let client = {client_type}::new("https://example.invalid", key).unwrap();
        let rendered = format!("{{client:?}}");
        assert!(!rendered.contains("sk-debug-probe"), "{{rendered}}");
    }}
}}
"#
    )
}

fn generate_api_mod_rs() -> String {
    "pub mod types;\n".into()
}

fn generate_flake_nix(spec: &ApiSpec) -> String {
    let app_name = spec.name.to_snake_case();
    let default_description = format!("{app_name} -- Rust CLI + MCP server");
    let description = spec.description.as_deref().unwrap_or(&default_description);

    format!(
        r#"{{
  description = "{app_name} -- {description}";

  nixConfig = {{
    allow-import-from-derivation = true;
  }};

  inputs = {{
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-25.11";
    crate2nix.url = "github:nix-community/crate2nix";
    flake-utils.url = "github:numtide/flake-utils";
    substrate = {{
      url = "github:pleme-io/substrate";
      inputs.nixpkgs.follows = "nixpkgs";
    }};
    devenv = {{
      url = "github:cachix/devenv";
      inputs.nixpkgs.follows = "nixpkgs";
    }};
  }};

  outputs = {{
    self,
    nixpkgs,
    crate2nix,
    flake-utils,
    substrate,
    devenv,
  }}:
    (import "${{substrate}}/lib/rust-tool-release-flake.nix" {{
      inherit nixpkgs crate2nix flake-utils devenv;
    }}) {{
      toolName = "{app_name}";
      src = self;
      repo = "pleme-io/{app_name}";
      crateOverrides = {{
        rmcp = attrs: {{
          CARGO_CRATE_NAME = "rmcp";
        }};
      }};
    }}
    // {{
      homeManagerModules.default = import ./module {{
        hmHelpers = import "${{substrate}}/lib/hm-service-helpers.nix" {{ lib = nixpkgs.lib; }};
      }};
    }};
}}
"#
    )
}

#[allow(clippy::too_many_lines)]
fn generate_module_nix(spec: &ApiSpec) -> String {
    let app_name = spec.name.to_snake_case();
    let app_upper = app_name.to_uppercase();
    let config_type_name = &spec.name;
    let base_url = spec
        .base_url
        .as_deref()
        .unwrap_or("https://api.example.com");

    format!(
        r#"# {config_type_name} home-manager module -- MCP server + CLI
#
# Namespace: services.{app_name}.*
#
# Provides:
#   - MCP server entry (consumed by claude/anvil for all AI agents)
#   - CLI binary in PATH
#   - Config file generation (~/.config/{app_name}/{app_name}.yaml)
#   - Env propagation: {app_upper}_CONFIG passed to MCP server process
#
# Usage:
#   services.{app_name}.package = inputs.{app_name}.packages.${{system}}.default;
#   services.{app_name}.enable = true;
#   services.{app_name}.mcp.enable = true;
{{ hmHelpers }}:
{{
  lib,
  config,
  pkgs,
  ...
}}:
with lib; let
  inherit (hmHelpers) mkMcpOptions mkMcpServerEntry;
  cfg = config.services.{app_name};
  mcpCfg = cfg.mcp;
  homeDir = config.home.homeDirectory;

  defaultApiKeyFile = "${{homeDir}}/.config/{app_name}/api-key";

  resolvedApiKeyFile =
    if cfg.settings.apiKeyFile != null
    then cfg.settings.apiKeyFile
    else defaultApiKeyFile;

  configFile = pkgs.writeText "{app_name}.yaml"
    (builtins.toJSON ({{
      api_url = cfg.settings.apiUrl;
      api_key_file = resolvedApiKeyFile;
    }}));

  mcpEnv = optionalAttrs cfg.settings.propagateApiKey {{
    {app_upper}_CONFIG = "${{configFile}}";
  }};
in {{
  options.services.{app_name} = {{
    enable = mkEnableOption "{app_name} -- CLI + MCP server";

    package = mkOption {{
      type = types.package;
      description = ''
        The {app_name} binary package. Must be set explicitly from your flake input:
          services.{app_name}.package = inputs.{app_name}.packages.''${{system}}.default;
      '';
    }};

    mcp = mkMcpOptions {{
      defaultPackage = pkgs.hello;
    }};

    settings = {{
      apiUrl = mkOption {{
        type = types.str;
        default = "{base_url}";
        description = "API base URL.";
      }};

      apiKeyFile = mkOption {{
        type = types.nullOr types.str;
        default = null;
        description = ''
          Path to file containing the API key.
          When null, defaults to ~/.config/{app_name}/api-key.
        '';
      }};

      propagateApiKey = mkOption {{
        type = types.bool;
        default = true;
        description = ''
          Pass config file path to the MCP server process via {app_upper}_CONFIG env.
          Ensures the MCP server can find the API key when launched by Claude
          Code or other MCP clients that don't inherit user environment.
        '';
      }};
    }};
  }};

  config = mkMerge [
    {{
      services.{app_name}.mcp.package = mkDefault cfg.package;
    }}

    (mkIf cfg.enable {{
      home.packages = [ cfg.package ];

      xdg.configFile."{app_name}/{app_name}.yaml".source = configFile;
    }})

    (mkIf mcpCfg.enable {{
      services.{app_name}.mcp.serverEntry = mkMcpServerEntry ({{
        command = "${{mcpCfg.package}}/bin/{app_name}";
      }} // optionalAttrs (mcpEnv != {{}}) {{
        env = mcpEnv;
      }});
    }})
  ];
}}
"#
    )
}

fn generate_gitignore() -> String {
    "/target\n/result\n".into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::AuthMethod;

    fn make_spec() -> ApiSpec {
        ApiSpec {
            name: "Pet Store".into(),
            description: Some("A sample pet store API.".into()),
            version: "2.0.0".into(),
            base_url: Some("https://api.petstore.example.com/v2".into()),
            auth: AuthMethod::Bearer,
            operations: vec![],
            types: vec![],
        }
    }

    #[test]
    fn scaffold_returns_expected_file_count() {
        let spec = make_spec();
        let files = generate_scaffold(&spec);
        assert_eq!(files.len(), 9);
    }

    #[test]
    fn scaffold_file_paths() {
        let spec = make_spec();
        let files = generate_scaffold(&spec);
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert!(paths.contains(&"Cargo.toml"));
        assert!(paths.contains(&"src/main.rs"));
        assert!(paths.contains(&"src/error.rs"));
        assert!(paths.contains(&"src/config.rs"));
        assert!(paths.contains(&"src/auth.rs"));
        assert!(paths.contains(&"src/api/mod.rs"));
        assert!(paths.contains(&"flake.nix"));
        assert!(paths.contains(&"module/default.nix"));
        assert!(paths.contains(&".gitignore"));
    }

    // -- Cargo.toml --

    #[test]
    fn cargo_toml_name() {
        let spec = make_spec();
        let content = generate_cargo_toml(&spec);
        assert!(content.contains("name = \"pet_store\""));
    }

    #[test]
    fn cargo_toml_version() {
        let spec = make_spec();
        let content = generate_cargo_toml(&spec);
        assert!(content.contains("version = \"2.0.0\""));
    }

    #[test]
    fn cargo_toml_version_is_semver_when_the_spec_gives_two_parts() {
        let mut spec = make_spec();
        spec.version = "3.0".into();
        assert!(generate_cargo_toml(&spec).contains("version = \"3.0.0\""));
        spec.version = "7".into();
        assert!(generate_cargo_toml(&spec).contains("version = \"7.0.0\""));
        spec.version = "1.2.3-beta".into();
        assert!(generate_cargo_toml(&spec).contains("version = \"1.2.3-beta\""));
    }

    #[test]
    fn cargo_toml_edition() {
        let spec = make_spec();
        let content = generate_cargo_toml(&spec);
        assert!(content.contains("edition = \"2024\""));
        assert!(content.contains("rust-version = \"1.89.0\""));
    }

    #[test]
    fn cargo_toml_dependencies() {
        let spec = make_spec();
        let content = generate_cargo_toml(&spec);
        assert!(content.contains("rmcp"));
        assert!(content.contains("reqwest"));
        assert!(content.contains("schemars"));
        assert!(content.contains("serde"));
        assert!(content.contains("serde_json"));
        assert!(content.contains("tokio"));
        assert!(content.contains("thiserror"));
        assert!(content.contains("clap"));
        assert!(content.contains("urlencoding"));
    }

    #[test]
    fn cargo_toml_release_profile() {
        let spec = make_spec();
        let content = generate_cargo_toml(&spec);
        assert!(content.contains("[profile.release]"));
        assert!(content.contains("lto = true"));
    }

    #[test]
    fn cargo_toml_clippy_lints() {
        let spec = make_spec();
        let content = generate_cargo_toml(&spec);
        assert!(content.contains("[lints.clippy]"));
        assert!(content.contains("pedantic = \"warn\""));
    }

    #[test]
    fn cargo_toml_description_from_spec() {
        let spec = make_spec();
        let content = generate_cargo_toml(&spec);
        assert!(content.contains("A sample pet store API."));
    }

    #[test]
    fn cargo_toml_default_description() {
        let mut spec = make_spec();
        spec.description = None;
        let content = generate_cargo_toml(&spec);
        assert!(content.contains("Rust CLI + MCP server for Pet Store"));
    }

    // -- main.rs --

    #[test]
    fn main_rs_has_cli_struct() {
        let spec = make_spec();
        let content = generate_main_rs(&spec);
        assert!(content.contains("#[derive(Parser)]"));
        assert!(content.contains("struct Cli {"));
        assert!(content.contains("#[command(subcommand)]"));
    }

    #[test]
    fn main_rs_has_serve_command() {
        let spec = make_spec();
        let content = generate_main_rs(&spec);
        assert!(content.contains("enum Command {"));
        assert!(content.contains("Serve,"));
    }

    #[test]
    fn main_rs_has_tokio_main() {
        let spec = make_spec();
        let content = generate_main_rs(&spec);
        assert!(content.contains("#[tokio::main]"));
    }

    #[test]
    fn main_rs_imports_config() {
        let spec = make_spec();
        let content = generate_main_rs(&spec);
        assert!(content.contains("use config::PetStoreConfig;"));
    }

    #[test]
    fn main_rs_has_tracing_init() {
        let spec = make_spec();
        let content = generate_main_rs(&spec);
        assert!(content.contains("fn init_tracing(json: bool)"));
    }

    // -- error.rs --

    #[test]
    fn error_rs_has_error_enum() {
        let spec = make_spec();
        let content = generate_error_rs(&spec);
        assert!(content.contains("pub enum PetStoreError {"));
        assert!(content.contains("Request("));
        assert!(content.contains("Api {"));
        assert!(content.contains("Json("));
        assert!(content.contains("NoApiKey {"));
    }

    #[test]
    fn error_rs_env_var_name() {
        let spec = make_spec();
        let content = generate_error_rs(&spec);
        assert!(content.contains("PET_STORE_API_KEY"));
    }

    #[test]
    fn error_rs_result_type_alias() {
        let spec = make_spec();
        let content = generate_error_rs(&spec);
        assert!(content.contains("pub type Result<T> = std::result::Result<T, PetStoreError>;"));
    }

    // -- config.rs --

    #[test]
    fn config_rs_struct() {
        let spec = make_spec();
        let content = generate_config_rs(&spec);
        assert!(content.contains("pub struct PetStoreConfig {"));
        assert!(content.contains("pub api_url: String,"));
        assert!(content.contains("pub api_key_file: PathBuf,"));
    }

    #[test]
    fn config_rs_default_base_url() {
        let spec = make_spec();
        let content = generate_config_rs(&spec);
        assert!(content.contains("https://api.petstore.example.com/v2"));
    }

    #[test]
    fn config_rs_default_base_url_fallback() {
        let mut spec = make_spec();
        spec.base_url = None;
        let content = generate_config_rs(&spec);
        assert!(content.contains("https://api.example.com"));
    }

    #[test]
    fn config_rs_load_method() {
        let spec = make_spec();
        let content = generate_config_rs(&spec);
        assert!(content.contains("pub fn load() -> Self"));
        assert!(content.contains("PET_STORE_CONFIG"));
    }

    #[test]
    fn config_rs_xdg_config() {
        let spec = make_spec();
        let content = generate_config_rs(&spec);
        assert!(content.contains("XDG_CONFIG_HOME"));
        assert!(content.contains("pet_store/pet_store.yaml"));
    }

    // -- auth.rs --

    #[test]
    fn auth_rs_resolve_function() {
        let spec = make_spec();
        let content = generate_auth_rs(&spec);
        assert!(content.contains("pub fn resolve_api_key("));
        assert!(content.contains("PetStoreConfig"));
        assert!(content.contains("PetStoreError"));
    }

    #[test]
    fn auth_rs_env_var() {
        let spec = make_spec();
        let content = generate_auth_rs(&spec);
        assert!(content.contains("PET_STORE_API_KEY"));
    }

    #[test]
    fn auth_rs_resolves_env_then_file_then_flag() {
        let content = generate_auth_rs(&make_spec());
        let env = content.find("Secret::from_env(API_KEY_ENV)").unwrap();
        let file = content.find("std::fs::read_to_string(&path)").unwrap();
        let flag = content.find("explicit.filter(").unwrap();
        assert!(env < file && file < flag, "order must be env > file > flag");
        assert!(content.contains("pub const API_KEY_ENV: &str = \"PET_STORE_API_KEY\";"));
    }

    #[test]
    fn auth_rs_returns_an_arc_secret() {
        let content = generate_auth_rs(&make_spec());
        assert!(content.contains("use cofre_secret::Secret;"));
        assert!(content.contains("-> Result<Arc<Secret>>"));
        assert!(!content.contains("Result<String>"));
    }

    #[test]
    fn auth_rs_ships_its_behaviour_tests() {
        let content = generate_auth_rs(&make_spec());
        assert!(content.contains("fn env_then_file_then_flag()"));
        assert!(content.contains("fn client_debug_never_shows_the_key()"));
        assert!(content.contains("use crate::client::PetStoreClient;"));
    }

    #[test]
    fn error_rs_no_api_key_text_omits_the_flag() {
        let content = generate_error_rs(&make_spec());
        let line = content
            .lines()
            .find(|l| l.contains("API key not found"))
            .unwrap();
        assert!(!line.contains("--api-key"), "{line}");
        assert!(line.contains("PET_STORE_API_KEY"));
        assert!(line.contains("(mode 0600)"));
    }

    #[test]
    fn cargo_toml_depends_on_cofre_secret() {
        let content = generate_cargo_toml(&make_spec());
        assert!(content.contains("cofre-secret = \"0.1\""));
    }

    #[test]
    fn main_rs_keeps_the_flag_but_warns_and_never_reads_it() {
        let content = generate_main_rs(&make_spec());
        assert!(content.contains("api_key: Option<String>,"));
        assert!(content.contains("warn_on_argv_api_key(cli.api_key.as_deref());"));
        assert!(content.contains("Set PET_STORE_API_KEY"));
        assert!(content.contains("~/.config/pet_store/api-key, mode 0600"));
    }

    #[test]
    fn auth_rs_expand_tilde() {
        let spec = make_spec();
        let content = generate_auth_rs(&spec);
        assert!(content.contains("fn expand_tilde("));
        assert!(content.contains("strip_prefix(\"~/\")"));
    }

    // -- api/mod.rs --

    #[test]
    fn api_mod_rs_declares_types() {
        let content = generate_api_mod_rs();
        assert_eq!(content, "pub mod types;\n");
    }

    // -- flake.nix --

    #[test]
    fn flake_nix_app_name() {
        let spec = make_spec();
        let content = generate_flake_nix(&spec);
        assert!(content.contains("pet_store"));
        assert!(content.contains("toolName = \"pet_store\""));
    }

    #[test]
    fn flake_nix_inputs() {
        let spec = make_spec();
        let content = generate_flake_nix(&spec);
        assert!(content.contains("nixpkgs.url"));
        assert!(content.contains("crate2nix.url"));
        assert!(content.contains("substrate"));
        assert!(content.contains("devenv"));
    }

    #[test]
    fn flake_nix_rmcp_crate_override() {
        let spec = make_spec();
        let content = generate_flake_nix(&spec);
        assert!(content.contains("crateOverrides"));
        assert!(content.contains("CARGO_CRATE_NAME = \"rmcp\""));
    }

    // -- module/default.nix --

    #[test]
    fn module_nix_service_namespace() {
        let spec = make_spec();
        let content = generate_module_nix(&spec);
        assert!(content.contains("services.pet_store"));
    }

    #[test]
    fn module_nix_mcp_options() {
        let spec = make_spec();
        let content = generate_module_nix(&spec);
        assert!(content.contains("mkMcpOptions"));
        assert!(content.contains("mkMcpServerEntry"));
    }

    #[test]
    fn module_nix_settings() {
        let spec = make_spec();
        let content = generate_module_nix(&spec);
        assert!(content.contains("apiUrl"));
        assert!(content.contains("apiKeyFile"));
        assert!(content.contains("propagateApiKey"));
    }

    #[test]
    fn module_nix_env_propagation() {
        let spec = make_spec();
        let content = generate_module_nix(&spec);
        assert!(content.contains("PET_STORE_CONFIG"));
    }

    // -- .gitignore --

    #[test]
    fn gitignore_content() {
        let content = generate_gitignore();
        assert!(content.contains("/target"));
        assert!(content.contains("/result"));
    }

    // -- Scaffold with no base_url falls back to example.com --

    #[test]
    fn config_rs_no_base_url_uses_fallback() {
        let mut spec = make_spec();
        spec.base_url = None;
        let content = generate_config_rs(&spec);
        assert!(content.contains("https://api.example.com"));
    }

    // -- Module nix with no base_url --

    #[test]
    fn module_nix_no_base_url_uses_fallback() {
        let mut spec = make_spec();
        spec.base_url = None;
        let content = generate_module_nix(&spec);
        assert!(content.contains("https://api.example.com"));
    }

    // -- Flake description with no spec description --

    #[test]
    fn flake_nix_no_description_uses_fallback() {
        let mut spec = make_spec();
        spec.description = None;
        let content = generate_flake_nix(&spec);
        assert!(content.contains("pet_store -- Rust CLI + MCP server"));
    }

    // -- Main.rs with no description --

    #[test]
    fn main_rs_no_description_uses_fallback() {
        let mut spec = make_spec();
        spec.description = None;
        let content = generate_main_rs(&spec);
        assert!(content.contains("pet_store CLI + MCP server"));
    }

    // -- Error.rs env var name follows snake_case UPPER pattern --

    #[test]
    fn error_rs_env_var_for_custom_name() {
        let mut spec = make_spec();
        spec.name = "My Cool API".into();
        let content = generate_error_rs(&spec);
        assert!(content.contains("MY_COOL_API_API_KEY"));
    }

    // -- Config loads from XDG + HOME --

    #[test]
    fn config_rs_has_home_fallback() {
        let spec = make_spec();
        let content = generate_config_rs(&spec);
        assert!(content.contains(".config/pet_store/pet_store.yaml"));
    }

    // -- Auth.rs expand_tilde handles non-tilde paths --

    #[test]
    fn auth_rs_has_expand_tilde() {
        let spec = make_spec();
        let content = generate_auth_rs(&spec);
        assert!(content.contains("fn expand_tilde("));
    }

    // -- Scaffold files are all non-empty --

    #[test]
    fn scaffold_files_all_non_empty() {
        let spec = make_spec();
        let files = generate_scaffold(&spec);
        for (path, content) in &files {
            assert!(
                !content.is_empty(),
                "scaffold file should not be empty: {path}"
            );
        }
    }

    // -- Different spec name produces different naming --

    #[test]
    fn scaffold_uses_spec_name() {
        let mut spec = make_spec();
        spec.name = "Widget Factory".into();
        let files = generate_scaffold(&spec);
        let cargo = files.iter().find(|(p, _)| p == "Cargo.toml").unwrap();
        assert!(cargo.1.contains("widget_factory"));

        let main = files.iter().find(|(p, _)| p == "src/main.rs").unwrap();
        assert!(main.1.contains("WidgetFactoryConfig"));

        let error = files.iter().find(|(p, _)| p == "src/error.rs").unwrap();
        assert!(error.1.contains("WidgetFactoryError"));
    }

    // -- flake.nix has homeManagerModules --

    #[test]
    fn flake_nix_has_hm_modules() {
        let spec = make_spec();
        let content = generate_flake_nix(&spec);
        assert!(content.contains("homeManagerModules.default"));
    }

    // -- module/default.nix has mkIf --

    #[test]
    fn module_nix_has_mkif() {
        let spec = make_spec();
        let content = generate_module_nix(&spec);
        assert!(content.contains("mkIf cfg.enable"));
        assert!(content.contains("mkIf mcpCfg.enable"));
    }

    // -- config.rs serde(default) attribute --

    #[test]
    fn config_rs_has_serde_default() {
        let spec = make_spec();
        let content = generate_config_rs(&spec);
        assert!(content.contains("#[serde(default)]"));
    }

    // -- auth.rs returns error for empty key file --

    #[test]
    fn auth_rs_handles_empty_key() {
        let spec = make_spec();
        let content = generate_auth_rs(&spec);
        assert!(content.contains("key.is_empty()"));
    }

    // -- main.rs has MCP server mode --

    #[test]
    fn main_rs_has_mcp_server_mode() {
        let spec = make_spec();
        let content = generate_main_rs(&spec);
        assert!(content.contains("mcp::run().await"));
    }

    // -- Cargo.toml has bin section --

    #[test]
    fn cargo_toml_has_bin_section() {
        let spec = make_spec();
        let content = generate_cargo_toml(&spec);
        assert!(content.contains("[[bin]]"));
        assert!(content.contains("path = \"src/main.rs\""));
    }
}
