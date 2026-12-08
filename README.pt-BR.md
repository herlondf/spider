<p align="center"><img src="packaging/linux/spider.png" width="112" alt="Spider"></p>

<h1 align="center">Spider</h1>

<p align="center"><b>Um cliente Git rápido e simpático para o desktop.</b><br>
Rust · egui · Linux, Windows e macOS · livre e de código aberto</p>

<p align="center">
  <a href="https://github.com/herlondf/spider/releases/latest"><img alt="Última versão" src="https://img.shields.io/github/v/release/herlondf/spider?color=c4428a"></a>
  <a href="https://github.com/herlondf/spider/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/herlondf/spider/ci.yml?branch=main&label=CI"></a>
  <a href="#licença"><img alt="Licença: MIT ou Apache-2.0" src="https://img.shields.io/badge/licen%C3%A7a-MIT%20%7C%20Apache--2.0-4e3391"></a>
</p>

<p align="center"><a href="README.md">Read in English</a></p>

<p align="center"><img src="docs/images/history-dark.webp" alt="O Spider mostrando o grafo de commits de um repositório" width="900"></p>

O Spider reúne o fluxo do Git numa janela só: um histórico fácil de ler,
stage por linha, rebase e conflitos sem sofrimento, pull requests e um
assistente de IA que pede permissão antes de mexer em qualquer coisa. Abre
repositórios grandes num piscar de olhos, sem conta e sem telemetria.

## Destaques

- **Histórico que dá para ler.** Grafo de branches colorido, busca por
  mensagem, autor, caminho ou conteúdo, e arrastar e soltar para fazer merge,
  rebase, reordenar ou juntar commits.
- **Stage do jeito certo.** Arquivos, trechos ou linhas soltas, diff lado a
  lado ou unificado, e um diff estrutural que ignora formatação.
- **Reescrever o histórico sem medo.** Rebase interativo, branches
  empilhadas, absorb, editor de conflitos em três vias com merge semântico e
  uma linha do tempo de operações que desfaz qualquer coisa.
- **Seu serviço Git integrado.** Pull requests com revisão, comentários nas
  linhas e checks de CI para GitHub, GitLab, Bitbucket, Azure DevOps e Gitea.
- **Um assistente de IA que pergunta antes.** Converse sobre o repositório,
  deixe que ele rode o Git por você, com confirmação e ponto de restauração
  antes de cada mudança, e receba sugestões para limpar branches já mescladas
  ou revisar o que é novo. Anthropic, OpenAI, modelos locais ou Claude Code.
- **Tudo à mão.** Terminal embutido, editor de hooks do Git, intenção de
  branch, Insights com mapa de atividade da equipe, Git LFS, submódulos,
  worktrees, bisect e Git-flow.
- **Em casa em qualquer computador.** Entre com o Google para sincronizar as
  configurações, com os segredos criptografados por uma senha que só você
  sabe.
- **Privado por padrão.** Sem conta e sem telemetria; a IA fica desligada até
  você ligar e mascara segredos antes de enviar qualquer coisa.

<table>
  <tr>
    <td><img src="docs/images/changes-dark.webp" alt="Stage de linhas soltas na tela de alterações locais"></td>
    <td><img src="docs/images/history-light.webp" alt="O histórico no tema claro"></td>
  </tr>
</table>

## Instalação

| Sistema | Como |
|---|---|
| **Linux** | `curl -fsSL https://raw.githubusercontent.com/herlondf/spider/main/get.sh \| sh`<br>ou o `.AppImage`, `.deb`, `.rpm` e Flatpak das [releases](https://github.com/herlondf/spider/releases/latest) |
| **Windows** | `irm https://raw.githubusercontent.com/herlondf/spider/main/get.ps1 \| iex`<br>ou o instalador das [releases](https://github.com/herlondf/spider/releases/latest) |
| **macOS** | o `.dmg` universal das [releases](https://github.com/herlondf/spider/releases/latest) |

O Spider precisa do `git` instalado, se atualiza sozinho quando sai uma
versão nova e guia a configuração na primeira vez que você abre.

## Compilar a partir do código

```sh
git clone https://github.com/herlondf/spider && cd spider
cargo run --release
```

## Saiba mais

- [Todas as funcionalidades e atalhos de teclado](docs/FEATURES.md) (em inglês)
- [Desenvolvimento, empacotamento e releases](docs/DEVELOPMENT.md) (em inglês)
- [Site](https://herlondf.github.io/spider/pt-BR/) · [Política de privacidade](https://herlondf.github.io/spider/privacy.html)

## Licença

O Spider tem licença dupla: [MIT](LICENSE-MIT) ou
[Apache 2.0](LICENSE-APACHE), à sua escolha.
