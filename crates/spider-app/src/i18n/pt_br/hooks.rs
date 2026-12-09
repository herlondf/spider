//! Strings of the hooks window and of branch intents.

pub static T: &[(&str, &str)] = &[
    // ----- Hooks window -----
    ("Git hooks", "Hooks do Git"),
    ("Git hooks…", "Hooks do Git…"),
    ("Git hooks of {}", "Hooks do Git de {}"),
    ("Edit hooks…", "Editar hooks…"),
    (
        "Scripts git runs before commits, pushes…",
        "Scripts que o git roda antes de commits, pushes…",
    ),
    ("Folder: {}", "Pasta: {}"),
    (
        "These hooks are managed by {}.",
        "Estes hooks são gerenciados por {}.",
    ),
    (
        "Change them in its configuration: it may overwrite edits made here.",
        "Altere-os na configuração dele: ele pode sobrescrever o que for editado aqui.",
    ),
    ("Edit anyway", "Editar mesmo assim"),
    ("Show all hooks", "Mostrar todos os hooks"),
    ("Pick a hook on the left.", "Escolha um hook à esquerda."),
    ("Active", "Ativo"),
    (
        "Off (not executable)",
        "Desligado (sem permissão de execução)",
    ),
    ("Off", "Desligado"),
    ("Sample only", "Só o exemplo"),
    ("Not set", "Não definido"),
    (
        "Before a commit is made; failing stops the commit.",
        "Antes de fazer um commit; se falhar, o commit não é feito.",
    ),
    (
        "Fills in the commit message before it is edited.",
        "Preenche a mensagem de commit antes da edição.",
    ),
    (
        "Checks the commit message; failing stops the commit.",
        "Verifica a mensagem de commit; se falhar, o commit não é feito.",
    ),
    (
        "After a commit, to notify or clean up.",
        "Depois de um commit, para avisar ou limpar algo.",
    ),
    (
        "Before a push; failing stops the push.",
        "Antes de um push; se falhar, o push não é feito.",
    ),
    (
        "Before a rebase; failing stops it.",
        "Antes de um rebase; se falhar, ele não é feito.",
    ),
    (
        "After a checkout or switch.",
        "Depois de um checkout ou switch.",
    ),
    ("After a merge or pull.", "Depois de um merge ou pull."),
    (
        "After an amend or a rebase rewrote commits.",
        "Depois que um amend ou rebase reescreveu commits.",
    ),
    (
        "Before a merge commit is made.",
        "Antes de fazer um commit de merge.",
    ),
    (
        "Before git gc --auto runs.",
        "Antes de o git gc --auto rodar.",
    ),
    (
        "Whenever references are updated.",
        "Sempre que referências são atualizadas.",
    ),
    (
        "Runs on the server side, in repositories that are pushed to.",
        "Roda no servidor, em repositórios que recebem push.",
    ),
    (
        "See githooks(5) for when git runs it.",
        "Veja githooks(5) para saber quando o git o roda.",
    ),
    ("Start from:", "Começar de:"),
    ("git's sample", "Exemplo do git"),
    (
        "Block commits on main and master",
        "Bloquear commits em main e master",
    ),
    (
        "Conventional commit message",
        "Mensagem no padrão Conventional Commits",
    ),
    ("Rust: cargo fmt --check", "Rust: cargo fmt --check"),
    (
        "Node: npm test before pushing",
        "Node: npm test antes do push",
    ),
    ("Reject conflict markers", "Recusar marcadores de conflito"),
    (
        "Add the issue number from the branch name",
        "Adicionar o número da issue a partir do nome da branch",
    ),
    ("Empty shell script", "Script shell vazio"),
    ("Saved.", "Salvo."),
    ("Restored.", "Restaurado."),
    ("Deleted.", "Apagado."),
    (
        "{} A copy of the old version: {}",
        "{} Uma cópia da versão anterior: {}",
    ),
    ("Turn off", "Desligar"),
    ("Turn on", "Ligar"),
    (
        "Keeps the file; git skips the hook",
        "Mantém o arquivo; o git deixa de rodar o hook",
    ),
    ("git runs the hook again", "O git volta a rodar o hook"),
    ("The hook is off.", "O hook está desligado."),
    ("The hook is on.", "O hook está ligado."),
    ("Earlier versions ({})", "Versões anteriores ({})"),
    (
        "Restore this version (the current one is kept as a copy)",
        "Restaurar esta versão (a atual fica guardada como cópia)",
    ),
    (
        "Delete the {} hook? A copy is kept and can be restored from Earlier versions.",
        "Apagar o hook {}? Uma cópia fica guardada e pode ser restaurada em Versões anteriores.",
    ),
    ("Run now", "Rodar agora"),
    ("Run the {} hook", "Rodar o hook {}"),
    (
        "Runs the hook as git would (git hook run), in the repository folder",
        "Roda o hook como o git faria (git hook run), na pasta do repositório",
    ),
    ("Save the hook first", "Salve o hook primeiro"),
    ("Only an active hook runs", "Só um hook ativo roda"),
    ("Arguments", "Argumentos"),
    (
        "{message file} becomes a file holding the test message",
        "{message file} vira um arquivo com a mensagem de teste",
    ),
    (
        "The output of Run now shows here.",
        "A saída de Rodar agora aparece aqui.",
    ),
    // ----- Branch intents -----
    ("Intent", "Intenção"),
    ("Branch intents", "Intenções das branches"),
    ("Intent of {}", "Intenção de {}"),
    ("Edit intent…", "Editar intenção…"),
    ("Write intent…", "Escrever intenção…"),
    ("Edit intent of {}…", "Editar intenção de {}…"),
    ("Write intent of {}…", "Escrever intenção de {}…"),
    ("Edit the intent", "Editar a intenção"),
    ("Remove intent", "Remover intenção"),
    (
        "Deletes the intent of this branch",
        "Apaga a intenção desta branch",
    ),
    ("Show or hide the plan", "Mostrar ou ocultar o plano"),
    ("plan of {}", "plano de {}"),
    ("{} of {} done", "{} de {} feitos"),
    ("{} ({} of {} done)", "{} ({} de {} feitos)"),
    ("Markdown", "Markdown"),
    ("Preview", "Pré-visualização"),
    (
        "What this branch is for, with a checklist. Kept in git notes ({}), it follows the branch through new commits and rebases.",
        "Para que serve esta branch, com uma checklist. Guardada em git notes ({}), ela acompanha a branch em novos commits e rebases.",
    ),
    ("Push intents to {}", "Enviar intenções para {}"),
    ("Fetch intents from {}", "Buscar intenções de {}"),
    (
        "Push branch intents to {}",
        "Enviar intenções das branches para {}",
    ),
    (
        "Fetch branch intents from {}",
        "Buscar intenções das branches de {}",
    ),
    (
        "Fetch branch intents with the automatic fetch",
        "Buscar as intenções das branches no fetch automático",
    ),
    (
        "Merges the plans other people pushed for their branches (git notes).",
        "Junta os planos que outras pessoas enviaram para as branches delas (git notes).",
    ),
];
