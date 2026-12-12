# Claude Accounts

Gerenciador leve (Rust + egui) para alternar entre contas do Claude Desktop usando a flag `--user-data-dir`.

- Lista contas (cada uma com sua pasta de dados) e importa automaticamente `%USERPROFILE%\AppData\Claude-*`.
- **Abrir**: fecha o Claude Desktop em execução (opcional) e abre com `--user-data-dir="<pasta>"`.
- Criar, renomear e remover contas (remover não apaga dados). Mostra qual conta está aberta.
- Só encerra processos do app desktop (`WindowsApps\Claude_*`), nunca o Claude Code CLI.

## Uso

```powershell
cargo run --release
```

Config em `%APPDATA%\ClaudeAccounts\profiles.json`. Executável padrão:
`%LOCALAPPDATA%\Microsoft\WindowsApps\claude-desktop.exe` (alterável no rodapé).
