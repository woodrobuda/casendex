// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::Ordering;

use casendex::ai::{self, Principal};
use casendex::pages::rcm_app;
use casendex::store::{bind_allowed, loopback_host};
use casendex::{AppError, Clock, Rcm};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "casendex",
    about = "Resource case management (research use only)"
)]
struct Cli {
    #[arg(long, env = "CASENDEX_DATABASE", default_value = "casendex.sqlite3")]
    database: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8081)]
        port: u16,
        #[arg(long)]
        tls_cert: Option<PathBuf>,
        #[arg(long)]
        tls_key: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        behind_tls_proxy: bool,
    },
    CreateToken {
        #[arg(long)]
        actor: String,
        #[arg(long, default_value = "read")]
        role: String,
    },
    RevokeToken {
        token_id: i64,
    },
    ListTokens,
    Ui {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8091)]
        port: u16,
        #[arg(long)]
        tls_cert: Option<PathBuf>,
        #[arg(long)]
        tls_key: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        behind_tls_proxy: bool,
        #[arg(long = "allowed-host")]
        allowed_host: Vec<String>,
    },
    Ai {
        #[command(subcommand)]
        command: AiCommand,
    },
}

#[derive(Subcommand)]
enum AiCommand {
    Mcp {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8766)]
        port: u16,
        #[arg(long, default_value_t = false)]
        allow_remote_bind: bool,
    },
    Web {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8765)]
        port: u16,
        #[arg(long, default_value_t = false)]
        allow_remote_bind: bool,
    },
    Tools,
    HashToken {
        #[arg(long)]
        principal: String,
        #[arg(long, default_value = "viewer")]
        role: String,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(2)
        }
    }
}

async fn run() -> Result<u8, AppError> {
    let cli = Cli::parse();
    if let Command::Ai { command } = &cli.command {
        return ai_main(&cli.database, command).await;
    }
    match cli.command {
        Command::Serve {
            host,
            port,
            tls_cert,
            tls_key,
            behind_tls_proxy,
        } => {
            check_bind(&host, tls_cert.as_ref(), tls_key.as_ref(), behind_tls_proxy)?;
            let store = Rcm::open(&cli.database, Clock::system()).await?;
            let tls = tls_cert.is_some();
            let app = casendex::httpapi::router(store, tls || behind_tls_proxy);
            let scheme = if tls { "https" } else { "http" };
            println!("Casendex listening on {scheme}://{host}:{port}");
            serve(app, &host, port, tls_cert, tls_key).await?;
            Ok(0)
        }
        Command::CreateToken { actor, role } => {
            let store = Rcm::open(&cli.database, Clock::system()).await?;
            println!("{}", store.create_token(&actor, &role).await?);
            Ok(0)
        }
        Command::RevokeToken { token_id } => {
            let store = Rcm::open(&cli.database, Clock::system()).await?;
            store.revoke_token(token_id).await?;
            println!("revoked token {token_id}");
            Ok(0)
        }
        Command::ListTokens => {
            let store = Rcm::open(&cli.database, Clock::system()).await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&store.list_tokens().await?)
                    .map_err(|_| AppError::Internal)?
            );
            Ok(0)
        }
        Command::Ui {
            host,
            port,
            tls_cert,
            tls_key,
            behind_tls_proxy,
            allowed_host,
        } => {
            check_bind(&host, tls_cert.as_ref(), tls_key.as_ref(), behind_tls_proxy)?;
            let store = Rcm::open(&cli.database, Clock::system()).await?;
            let app = rcm_app(store);
            {
                let mut hosts = app.allowed_hosts.lock().expect("hosts");
                for host_name in &allowed_host {
                    hosts.insert(host_name.to_ascii_lowercase());
                }
                if !loopback_host(&host)
                    && hosts.len() == casendex::webui::loopback_hosts().len()
                    && hosts
                        .iter()
                        .all(|h| casendex::webui::loopback_hosts().contains(h))
                {
                    return Err(AppError::Msg(
                        "binding beyond loopback requires --allowed-host for the public host name"
                            .into(),
                    ));
                }
            }
            app.tls
                .store(tls_cert.is_some() || behind_tls_proxy, Ordering::Relaxed);
            let scheme = if tls_cert.is_some() { "https" } else { "http" };
            println!("Casendex web UI on {scheme}://{host}:{port}/ (Ctrl+C to stop)");
            serve(app.router(), &host, port, tls_cert, tls_key).await?;
            Ok(0)
        }
        Command::Ai { .. } => Ok(0),
    }
}

async fn ai_main(database: &PathBuf, command: &AiCommand) -> Result<u8, AppError> {
    let env = std::env::vars().collect::<HashMap<_, _>>();
    if !ai::ai_enabled(&env) {
        eprintln!("casendex: {}", ai::disabled_message());
        return Ok(3);
    }
    match command {
        AiCommand::HashToken { principal, role } => {
            if role != "viewer" && role != "analyst" {
                return Err(AppError::bad("role must be viewer or analyst"));
            }
            let token = casendex::util::token_urlsafe(32);
            let digest = casendex::util::sha256_hex(token.as_bytes());
            println!("token (give to the user once; it is not stored): {token}");
            println!("REPO_AI_TOKENS entry: {principal}:{role}:{digest}");
            Ok(0)
        }
        AiCommand::Tools => {
            let store = Rcm::open(database, Clock::system()).await?;
            let runtime = ai::build_runtime(&store, &env).map_err(AppError::Msg)?;
            let principal = Principal {
                id: "local".into(),
                role: "analyst".into(),
                channel: "cli".into(),
            };
            for tool in runtime.registry.available(&principal) {
                println!(
                    "{}",
                    casendex::util::py_dumps(&serde_json::json!({
                        "name": tool.name,
                        "min_role": tool.min_role,
                        "description": tool.description,
                    }))
                );
            }
            Ok(0)
        }
        AiCommand::Web {
            host,
            port,
            allow_remote_bind,
        }
        | AiCommand::Mcp {
            host,
            port,
            allow_remote_bind,
        } => {
            if !loopback_host(host) && !allow_remote_bind {
                return Err(AppError::Msg(
                    "refusing to bind the AI layer to a non-loopback address; pass --allow-remote-bind".into(),
                ));
            }
            let store = Rcm::open(database, Clock::system()).await?;
            let runtime =
                std::sync::Arc::new(ai::build_runtime(&store, &env).map_err(AppError::Msg)?);
            let app = ai::ai_router(runtime).map_err(AppError::Msg)?;
            println!("casendex AI on http://{host}:{port} (advisory, read-only)");
            serve(app, host, *port, None, None).await?;
            Ok(0)
        }
    }
}

fn check_bind(
    host: &str,
    cert: Option<&PathBuf>,
    key: Option<&PathBuf>,
    behind: bool,
) -> Result<(), AppError> {
    if cert.is_some() != key.is_some() {
        return Err(AppError::bad(
            "--tls-cert and --tls-key must be given together",
        ));
    }
    bind_allowed(host, cert.is_some(), behind)
}

async fn serve(
    app: axum::Router,
    host: &str,
    port: u16,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
) -> Result<(), AppError> {
    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .map_err(|_| AppError::Msg("invalid bind address".into()))?;
    if let (Some(cert), Some(key)) = (cert, key) {
        let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key)
            .await
            .map_err(|_| AppError::Msg("unable to load TLS certificate".into()))?;
        axum_server::bind_rustls(addr, config)
            .serve(app.into_make_service())
            .await
            .map_err(|_| AppError::Msg("server stopped".into()))?;
    } else {
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .map_err(|_| AppError::Msg("unable to bind".into()))?;
        axum::serve(listener, app)
            .await
            .map_err(|_| AppError::Msg("server stopped".into()))?;
    }
    Ok(())
}
