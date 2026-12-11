//! Strings of the UI review: dialogs, settings, wizard and palette.

pub static T: &[(&str, &str)] = &[
    (
        "This repository has no remotes yet. Add the address of the repository on GitHub, GitLab or your server to fetch, pull and push.",
        "Este repositório ainda não tem remotos. Adicione o endereço do repositório no GitHub, GitLab ou no seu servidor para fazer fetch, pull e push.",
    ),
    (
        "The remotes have no branches here yet: fetch them first, then pick the one to track.",
        "Os remotos ainda não têm branches aqui: faça fetch primeiro e depois escolha qual acompanhar.",
    ),
    (
        "Remote branch tracked by {}",
        "Branch remota acompanhada por {}",
    ),
    ("Restore default", "Restaurar padrão"),
    ("Git services", "Serviços Git"),
    ("Connected (GitHub CLI)", "Conectada (GitHub CLI)"),
    (
        "Removes the selected account from Spider",
        "Remove do Spider a conta selecionada",
    ),
    (
        "Add an account of GitHub, GitLab, Bitbucket, Azure DevOps or Gitea to see its details and repositories.",
        "Adicione uma conta do GitHub, GitLab, Bitbucket, Azure DevOps ou Gitea para ver os detalhes e os repositórios.",
    ),
    (
        "Azure DevOps does not accept {} keys, only RSA.",
        "O Azure DevOps não aceita chaves {}, só RSA.",
    ),
    ("Generate an RSA key…", "Gerar uma chave RSA…"),
    ("(not for Azure DevOps)", "(não serve no Azure DevOps)"),
    ("As patch", "Como patch"),
    ("Branch name", "Nome da branch"),
    ("Branch {}", "Branch {}"),
    ("Commit hash", "Hash do commit"),
    ("Link on {}", "Link no {}"),
    ("Short hash", "Hash curto"),
    ("Tag {}", "Tag {}"),
    ("Upstream {}", "Upstream {}"),
    ("Loading {}…", "Carregando {}…"),
    (
        "Discard folder changes…",
        "Descartar as alterações da pasta…",
    ),
    ("{} of {} ready", "{} de {} prontos"),
    (
        "Large histories take a moment the first time.",
        "Históricos grandes levam um momento na primeira vez.",
    ),
];
