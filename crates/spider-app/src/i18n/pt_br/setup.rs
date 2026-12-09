//! The first-run setup assistant.

pub static T: &[(&str, &str)] = &[
    ("(skipped)", "(pulado)"),
    (
        "A few steps and you are ready. Every step can be skipped and changed later in Settings.",
        "Alguns passos e está tudo pronto. Qualquer passo pode ser pulado e mudado depois em Configurações.",
    ),
    (
        "Add a key to my account…",
        "Adicionar uma chave à minha conta…",
    ),
    ("Add projects folder…", "Adicionar pasta de projetos…"),
    ("Back", "Voltar"),
    ("Finish later", "Terminar depois"),
    (
        "Generates or picks a key and uploads it to GitHub, GitLab or Gitea",
        "Gera ou escolhe uma chave e a envia ao GitHub, GitLab ou Gitea",
    ),
    ("Git identity", "Identidade Git"),
    ("Go to the end", "Ir para o fim"),
    ("Good to know", "Bom saber"),
    (
        "New: a setup assistant in Help > Setup wizard…",
        "Novo: um assistente de configuração em Ajuda > Assistente de configuração…",
    ),
    ("Next", "Avançar"),
    (
        "Not now? \"Skip\" goes on; File > Sync (Google)… has it later.",
        "Agora não? \"Pular\" segue em frente; depois está em Arquivo > Sincronização (Google)…",
    ),
    (
        "Not now? \"Skip\" goes on; Settings > AI has the same choices later.",
        "Agora não? \"Pular\" segue em frente; Configurações > IA tem as mesmas opções depois.",
    ),
    ("Open Spider", "Abrir o Spider"),
    (
        "Optional. Spider can write commit messages and pull request descriptions, explain changes and review branches with the provider you pick. Nothing is sent until you turn it on.",
        "Opcional. O Spider pode escrever mensagens de commit e descrições de pull request, explicar mudanças e revisar branches com o provedor que você escolher. Nada é enviado até você ligar.",
    ),
    (
        "Or start with one repository",
        "Ou comece com um repositório",
    ),
    (
        "Pick the folder where you keep your projects: Spider finds the repositories in it and lists them in the Repository Manager.",
        "Escolha a pasta onde ficam seus projetos: o Spider encontra os repositórios nela e os lista no Gerenciador de repositórios.",
    ),
    ("Saved", "Salvo"),
    ("Set up", "Configurar"),
    ("Set up Spider", "Configurar o Spider"),
    ("Setup wizard…", "Assistente de configuração…"),
    (
        "Sign in to GitHub, GitLab, Bitbucket, Azure DevOps or Gitea to see pull requests, issues and CI, and to clone your repositories.",
        "Entre no GitHub, GitLab, Bitbucket, Azure DevOps ou Gitea para ver pull requests, issues e CI, e para clonar seus repositórios.",
    ),
    ("Step {} of {}", "Passo {} de {}"),
    (
        "The GitHub CLI is signed in: Spider uses that login for github.com.",
        "A CLI do GitHub está conectada: o Spider usa esse login para o github.com.",
    ),
    (
        "This does not look like an email address.",
        "Isso não parece um endereço de e-mail.",
    ),
    (
        "This is what is set up. Anything can be changed in Settings, and this assistant is in Help > Setup wizard…",
        "Isto é o que está configurado. Tudo pode ser mudado em Configurações, e este assistente fica em Ajuda > Assistente de configuração…",
    ),
    ("Type your email.", "Digite seu e-mail."),
    ("Type your name.", "Digite seu nome."),
    ("Use my Google account ({})", "Usar minha conta Google ({})"),
    ("Welcome", "Boas-vindas"),
    ("Welcome to Spider", "Boas-vindas ao Spider"),
    (
        "With an SSH key, git talks to GitHub, GitLab and other servers without asking for passwords. Use a key you have or generate a new one.",
        "Com uma chave SSH, o git conversa com GitHub, GitLab e outros servidores sem pedir senha. Use uma chave que você já tem ou gere uma nova.",
    ),
    (
        "Your name and email go into every commit (git config --global).",
        "Seu nome e e-mail vão em todo commit (git config --global).",
    ),
    (
        "Your settings were brought from Google Drive. The steps they cover can be skipped.",
        "Suas configurações vieram do Google Drive. Os passos que elas cobrem podem ser pulados.",
    ),
];
