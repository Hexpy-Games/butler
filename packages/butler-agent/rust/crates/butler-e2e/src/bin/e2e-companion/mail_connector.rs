#[tokio::main]
pub(crate) async fn run() {
    std::process::exit(butler_mail_connector::run_process().await);
}
