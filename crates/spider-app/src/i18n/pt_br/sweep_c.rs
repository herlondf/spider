//! Strings of the UI/UX sweep: empty states, start screen, overview,
//! intents, AI review and stacks.

pub static T: &[(&str, &str)] = &[
    // ----- Overview -----
    ("1 changed file", "1 arquivo alterado"),
    ("1 extra worktree", "1 worktree extra"),
    ("{} extra worktrees", "{} worktrees extras"),
    ("1 submodule", "1 submódulo"),
    // ----- Start screen: workspaces -----
    (
        "Each workspace remembers its own set of open tabs.",
        "Cada espaço de trabalho lembra o próprio conjunto de abas abertas.",
    ),
    (
        "New workspace, e.g. Work/Client",
        "Novo espaço, ex.: Trabalho/Cliente",
    ),
    (
        "A / in the name puts it inside another workspace",
        "Uma / no nome coloca o espaço dentro de outro",
    ),
    // ----- Pull requests and issues without a hosted remote -----
    (
        "Add a remote on GitHub, GitLab, Bitbucket, Azure DevOps or Gitea, and connect the account to see its pull requests and issues.",
        "Adicione um remoto no GitHub, GitLab, Bitbucket, Azure DevOps ou Gitea e conecte a conta para ver os pull requests e as issues.",
    ),
    ("Connect an account…", "Conectar uma conta…"),
    // ----- Notifications -----
    (
        "Notifications come from a connected GitHub account.",
        "As notificações vêm de uma conta do GitHub conectada.",
    ),
    ("Connect a GitHub account…", "Conectar uma conta do GitHub…"),
    // ----- Git LFS -----
    (
        "Install it from git-lfs.com (or your package manager), then check again.",
        "Instale pelo git-lfs.com (ou pelo gerenciador de pacotes) e verifique de novo.",
    ),
    // ----- Intent template -----
    ("Goal", "Objetivo"),
    ("Plan", "Plano"),
    ("Out of scope", "Fora do escopo"),
    // ----- AI review -----
    (
        "Compares what {} adds since it left {}.",
        "Compara o que {} adiciona desde que saiu de {}.",
    ),
    // ----- Stacks -----
    (
        "⚠ marks branches not based on the latest commit of the one below: restack to fix.",
        "⚠ marca branches que não partem do último commit da branch abaixo: reempilhe para corrigir.",
    ),
];
