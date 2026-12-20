use clap::Parser;

#[derive(Parser, Debug, Clone)]
#[command(name = "crystal-client-bin")]
pub(crate) struct Cli {
    #[arg(long)]
    pub(crate) config: Option<String>,
    #[arg(long)]
    pub(crate) server: Option<String>,
    #[arg(long)]
    pub(crate) account: Option<String>,
    #[arg(long)]
    pub(crate) password: Option<String>,
    #[arg(long)]
    pub(crate) start: Option<i32>,

    /// 保留原启动参数。现在默认进入图形界面。
    #[arg(long,conflicts_with="runtime_chat")]
    pub(crate) login_ui: bool,
    /// 开发用网络调试控制台。
    #[arg(long)]
    pub(crate) runtime_chat:bool,
    #[arg(long)]
    pub(crate) map_dir:Option<String>,
    #[arg(long)]
    pub(crate) font:Option<String>,
    #[arg(long)]
    pub(crate) data_dir: Option<String>,

    #[arg(long)]
    pub(crate) lib_test: bool,
    #[arg(long)]
    pub(crate) lib_path: Option<String>,
    #[arg(long, default_value_t = 1084)]
    pub(crate) lib_index: usize,
}
