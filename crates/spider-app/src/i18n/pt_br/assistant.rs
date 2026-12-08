//! Strings of the AI assistant panel and its routines.

pub static T: &[(&str, &str)] = &[
    ("Assistant", "Assistente"),
    ("AI assistant", "Assistente de IA"),
    (
        "AI assistant: {} suggestions or approvals waiting",
        "Assistente de IA: {} sugestões ou aprovações aguardando",
    ),
    (
        "Show / hide the AI assistant",
        "Mostrar / ocultar o assistente de IA",
    ),
    ("Assistant: {}", "Assistente: {}"),
    ("AI review of {}", "Revisão por IA de {}"),
    ("New pull request: {}", "Novo pull request: {}"),
    ("New conversation", "Nova conversa"),
    (
        "Ask about this repository: what changed, why a branch diverged, how to undo something. The assistant reads the repository on its own and asks before changing anything.",
        "Pergunte sobre este repositório: o que mudou, por que uma branch divergiu, como desfazer algo. O assistente lê o repositório sozinho e pede confirmação antes de alterar qualquer coisa.",
    ),
    (
        "Ask about this repository…",
        "Pergunte sobre este repositório…",
    ),
    ("Ask the assistant", "Perguntar ao assistente"),
    (
        "Attach the diff of the local changes",
        "Anexar o diff das alterações locais",
    ),
    ("Attach the selected commit", "Anexar o commit selecionado"),
    (
        "Enter to send, Shift+Enter for a new line",
        "Enter envia, Shift+Enter quebra a linha",
    ),
    ("Send", "Enviar"),
    ("Stopped.", "Interrompido."),
    (
        "The answer was cut at the output limit.",
        "A resposta foi cortada no limite de saída.",
    ),
    (
        "This AI service can't use tools: the assistant only answers with text and can't look at the repository or run commands. Choose Ollama, OpenAI or Anthropic in Settings > AI for that.",
        "Este serviço de IA não usa ferramentas: o assistente só responde com texto e não consegue olhar o repositório nem rodar comandos. Para isso, escolha Ollama, OpenAI ou Anthropic em Configurações > IA.",
    ),
    ("{} (lines {}–{})", "{} (linhas {}–{})"),
    // Approval cards.
    ("Run this command?", "Executar este comando?"),
    (
        "A restore point is taken first.",
        "Um ponto de restauração é criado antes.",
    ),
    ("Decline", "Recusar"),
    ("Declined", "Recusado"),
    ("Failed", "Falhou"),
    (
        "Rewrites or deletes branches on the remote, for everyone.",
        "Reescreve ou apaga branches no remoto, para todos.",
    ),
    (
        "Throws away local changes that are not committed.",
        "Descarta alterações locais que não foram commitadas.",
    ),
    (
        "Deletes branches, tags or stashes.",
        "Apaga branches, tags ou stashes.",
    ),
    (
        "Rewrites the history of the repository.",
        "Reescreve o histórico do repositório.",
    ),
    // Suggestions.
    ("Run…", "Executar…"),
    ("Review", "Revisar"),
    ("Not now", "Agora não"),
    ("Don't ask again", "Não perguntar de novo"),
    (
        "Hide this suggestion until the situation changes",
        "Ocultar esta sugestão até a situação mudar",
    ),
    ("{} What do you suggest?", "{} O que você sugere?"),
    (
        "The folder of the worktree {} no longer exists.",
        "A pasta do worktree {} não existe mais.",
    ),
    (
        "The worktree {} ({}) is merged into {}.",
        "O worktree {} ({}) já foi mesclado em {}.",
    ),
    (
        "{} branches are already merged into {}: {}",
        "{} branches já foram mescladas em {}: {}",
    ),
    (
        "{} branches lost their upstream (deleted on the remote): {}",
        "{} branches perderam o upstream (apagado no remoto): {}",
    ),
    (
        "Do you want me to review the branch {}? ({} commits not in {})",
        "Quer que eu revise a branch {}? ({} commits que não estão em {})",
    ),
    (
        "{} commits on {} have not been pushed for {} days.",
        "{} commits em {} estão sem push há {} dias.",
    ),
    (
        "{} stashes are older than {} days.",
        "{} stashes têm mais de {} dias.",
    ),
    (
        "A {} stopped halfway and waits to be continued or aborted.",
        "Um {} parou no meio e aguarda ser continuado ou abortado.",
    ),
    // Settings > AI > Routines.
    ("Routines", "Rotinas"),
    (
        "Suggest things to do in the assistant panel",
        "Sugerir o que fazer no painel do assistente",
    ),
    (
        "Found with git alone, in the background, without sending anything to a model.",
        "Detectado só com o git, em segundo plano, sem enviar nada a nenhum modelo.",
    ),
    (
        "Worktrees whose folder is gone or whose branch is merged",
        "Worktrees cuja pasta sumiu ou cuja branch já foi mesclada",
    ),
    (
        "Local branches already merged into the default branch",
        "Branches locais já mescladas na branch padrão",
    ),
    (
        "Local branches whose upstream was deleted",
        "Branches locais cujo upstream foi apagado",
    ),
    (
        "Offer to review the current branch",
        "Oferecer revisão da branch atual",
    ),
    (
        "Commits not pushed for more than",
        "Commits sem push há mais de",
    ),
    ("Stashes older than", "Stashes com mais de"),
    (
        "A merge or rebase stopped halfway",
        "Um merge ou rebase parado no meio",
    ),
    (
        "Show the {} hidden suggestions again",
        "Mostrar de novo as {} sugestões ocultas",
    ),
];
