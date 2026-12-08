//! Account & Sync: Google sign-in and settings sync.

pub static T: &[(&str, &str)] = &[
    ("AI settings", "Configurações de IA"),
    ("Account & Sync", "Conta e sincronização"),
    ("Account & Sync…", "Conta e sincronização…"),
    (
        "Account tokens and AI keys are encrypted on this computer (Argon2id and XChaCha20-Poly1305) before they reach Google Drive.",
        "Tokens de contas e chaves de IA são criptografados neste computador (Argon2id e XChaCha20-Poly1305) antes de chegarem ao Google Drive.",
    ),
    (
        "Appearance, language, history, diff, commit, Git and safety options",
        "Aparência, idioma e opções de histórico, diff, commit, Git e segurança",
    ),
    ("Change password…", "Trocar senha…"),
    (
        "Choose a sync password. You will type it once on each computer you sign in on.",
        "Escolha uma senha de sincronização. Você a digita uma vez em cada computador em que entrar.",
    ),
    ("Client ID", "ID do cliente"),
    ("Client secret", "Segredo do cliente"),
    ("Delete synced data…", "Apagar dados sincronizados…"),
    (
        "Delete the synced settings from your Google Drive and sign out? This computer keeps its settings.",
        "Apagar as configurações sincronizadas do seu Google Drive e sair? Este computador mantém as configurações dele.",
    ),
    (
        "Encrypted with your sync password",
        "Criptografados com sua senha de sincronização",
    ),
    (
        "Forgot it? Set a new password below: this computer's tokens are synced with it, and the other computers ask for it.",
        "Esqueceu? Defina uma nova senha abaixo: os tokens deste computador passam a ser sincronizados com ela, e os outros computadores vão pedi-la.",
    ),
    (
        "GitHub, GitLab… accounts and their options (tokens only with the sync password)",
        "Contas do GitHub, GitLab… e suas opções (tokens só com a senha de sincronização)",
    ),
    (
        "Google did not allow offline access. Remove Spider at myaccount.google.com/permissions and sign in again.",
        "O Google não permitiu acesso offline. Remova o Spider em myaccount.google.com/permissions e entre de novo.",
    ),
    ("Google sign-in: {}", "Login do Google: {}"),
    (
        "Google did not allow Spider to keep its settings in your Drive. Sign in again (sign out first if needed) and, on Google's page, tick the box \"See, create and delete its own configuration data in your Google Drive\".",
        "O Google não permitiu que o Spider guardasse as configurações no seu Drive. Entre de novo (saia antes, se precisar) e, na página do Google, marque a caixa \"Ver, criar e excluir os próprios dados de configuração no Google Drive\".",
    ),
    ("Hosted service accounts", "Contas de serviços hospedados"),
    ("How to set it up", "Como configurar"),
    ("Identity profiles", "Perfis de identidade"),
    ("Last synced {}", "Última sincronização {}"),
    (
        "Names, colors, groups, issue links and workspaces; repositories not cloned on this computer are listed to clone",
        "Nomes, cores, grupos, links de issues e workspaces; repositórios não clonados neste computador aparecem para clonar",
    ),
    (
        "Names, emails and signing keys of your profiles",
        "Nomes, e-mails e chaves de assinatura dos seus perfis",
    ),
    (
        "Never synced: window size, open tabs, caches, the git program, the terminal and other tools of this computer.",
        "Nunca sincronizados: tamanho da janela, abas abertas, caches, o programa git, o terminal e outras ferramentas deste computador.",
    ),
    ("New sync password", "Nova senha de sincronização"),
    (
        "No folder for Spider's settings",
        "Sem pasta para as configurações do Spider",
    ),
    ("Not on this computer", "Não está neste computador"),
    ("Not synced yet", "Ainda não sincronizado"),
    ("Open the page again", "Abrir a página de novo"),
    ("Preferences", "Preferências"),
    (
        "Provider, models and prompts (keys only with the sync password)",
        "Provedor, modelos e prompts (chaves só com a senha de sincronização)",
    ),
    ("Repeat it", "Repita"),
    ("Repositories and workspaces", "Repositórios e workspaces"),
    ("Save password", "Salvar senha"),
    (
        "Set up a Google OAuth client first (see Advanced)",
        "Configure antes um cliente OAuth do Google (veja Avançado)",
    ),
    (
        "Settings sync failed: {}",
        "A sincronização das configurações falhou: {}",
    ),
    ("Settings sync: {}", "Sincronização das configurações: {}"),
    (
        "Sign in to your accounts again on each computer.",
        "Entre nas suas contas de novo em cada computador.",
    ),
    ("Sign in with Google", "Entrar com o Google"),
    (
        "Sign in with Google to keep Spider's settings the same on every computer. They are kept in a hidden folder of your own Google Drive that only Spider can see; there is no Spider server.",
        "Entre com o Google para ter as mesmas configurações do Spider em todo computador. Elas ficam numa pasta oculta do seu próprio Google Drive que só o Spider vê; não há servidor do Spider.",
    ),
    ("Signed in as {}", "Conectado como {}"),
    ("Signed out of Google", "Você saiu do Google"),
    (
        "Spider cannot recover this password. If you lose it, the synced tokens and keys are lost (your other settings are not): set a new one and sign in to your accounts again.",
        "O Spider não consegue recuperar esta senha. Se você perdê-la, os tokens e chaves sincronizados se perdem (as outras configurações não): defina uma nova e entre nas suas contas de novo.",
    ),
    ("Sync now", "Sincronizar agora"),
    ("Sync password", "Senha de sincronização"),
    ("Sync password saved", "Senha de sincronização salva"),
    (
        "Sync them, encrypted with a sync password",
        "Sincronizá-los, criptografados com uma senha de sincronização",
    ),
    (
        "Synced from your other computers.",
        "Sincronizados dos seus outros computadores.",
    ),
    (
        "Synced settings deleted",
        "Configurações sincronizadas apagadas",
    ),
    (
        "Synced tokens and keys need the sync password",
        "Os tokens e chaves sincronizados precisam da senha de sincronização",
    ),
    (
        "Synced tokens and keys unlocked",
        "Tokens e chaves sincronizados desbloqueados",
    ),
    ("Syncing settings…", "Sincronizando configurações…"),
    ("Syncing…", "Sincronizando…"),
    (
        "The Google OAuth client (type \"Desktop app\") Spider signs in with. Builds from GitHub have one; a self-built Spider needs its own.",
        "O cliente OAuth do Google (tipo \"App para computador\") com que o Spider entra. As versões do GitHub já têm um; um Spider compilado por você precisa do seu.",
    ),
    ("The passwords differ.", "As senhas são diferentes."),
    (
        "This copy of Spider has no Google client set up. Create one (it takes a few minutes) and enter it under Advanced.",
        "Esta cópia do Spider não tem um cliente do Google configurado. Crie um (leva poucos minutos) e informe-o em Avançado.",
    ),
    ("Tokens and API keys", "Tokens e chaves de API"),
    (
        "Tokens and keys were synced from another computer. Enter the sync password you chose there.",
        "Tokens e chaves foram sincronizados de outro computador. Digite a senha de sincronização que você escolheu lá.",
    ),
    ("Unlock", "Desbloquear"),
    ("Use at least 8 characters.", "Use pelo menos 8 caracteres."),
    (
        "Waiting for you to allow Spider in the browser…",
        "Aguardando você permitir o Spider no navegador…",
    ),
    ("What to sync", "O que sincronizar"),
    ("Wrong sync password", "Senha de sincronização errada"),
    (
        "Your browser opens; allow Spider there and come back. Spider asks only for your name, email and its own folder in Drive.",
        "O navegador abre; permita o Spider lá e volte. O Spider pede só seu nome, e-mail e a pasta dele no Drive.",
    ),
    (
        "Your changes to the keyboard shortcuts",
        "Suas alterações nos atalhos de teclado",
    ),
    ("Your custom commands", "Seus comandos personalizados"),
    ("built in", "embutido"),
    (
        "no Google client is set up",
        "nenhum cliente do Google configurado",
    ),
    ("sign in again", "entre de novo"),
    ("↻ Account & Sync", "↻ Conta e sincronização"),
];
