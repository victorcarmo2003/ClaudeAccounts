# Claude Accounts

Gerenciador leve (Rust + egui) para alternar entre contas do Claude Desktop usando a flag `--user-data-dir`.

## Recursos

- **Contas**: cada conta é uma pasta de dados; o app importa `%USERPROFILE%\AppData\Claude-*` e já vem com a `Claude-Work` de exemplo.
- **Launch**: fecha o Claude aberto (opcional) e abre com `--user-data-dir="<pasta>"`. Contas abertas ficam no topo.
- **Sessão**: mostra se o login da conta está válido, expirando ou expirado (lido do cookie da pasta da conta).
- **Puxar histórico do Code** (ao salvar o popup de uma conta):
  - **Fork**: copia as conversas que faltam, uma vez (com backup).
  - **Sync**: espelha os `local_*.json` entre as duas contas nos dois sentidos enquanto o app está aberto. *(Não usa junction: o Claude Desktop recusa pastas de sessão com link.)*
- **Bandeja**: minimizar esconde na bandeja do Windows; duplo clique reabre.
- **Atualização automática**: verifica o GitHub Releases ao abrir e atualiza com um clique.

## Instalar

Baixe em [Releases](https://github.com/victorcarmo2003/ClaudeAccounts/releases):

- `ClaudeAccounts-<versão>.msi` — instalador por usuário (sem administrador), com atalho no menu Iniciar e na área de trabalho; ou
- `claude-accounts.exe` — executável solto.

O instalador/exe não é assinado; o SmartScreen pode avisar na primeira execução.

## Compilar

```powershell
cargo run --release
```

### Gerar o MSI

Precisa do [WiX Toolset 3](https://github.com/wixtoolset/wix3/releases) (`candle.exe`/`light.exe`):

```powershell
.\installer\build-msi.ps1 -Wix "C:\caminho\wix3\bin"
```

Config em `%APPDATA%\ClaudeAccounts\profiles.json`. Backups em `%APPDATA%\ClaudeAccounts\backups`.
