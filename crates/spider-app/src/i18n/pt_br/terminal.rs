//! Strings of the built-in terminal.

pub static T: &[(&str, &str)] = &[
    ("Terminal", "Terminal"),
    (
        "Show / hide the built-in terminal",
        "Mostrar / ocultar o terminal integrado",
    ),
    ("Show the built-in terminal", "Mostrar o terminal integrado"),
    ("Hide the built-in terminal", "Ocultar o terminal integrado"),
    ("Hide the terminal", "Ocultar o terminal"),
    ("Open in external terminal", "Abrir no terminal externo"),
    ("Restart the shell", "Reiniciar o shell"),
    ("Clear", "Limpar"),
    ("Copy", "Copiar"),
    ("Paste", "Colar"),
    ("Try again", "Tentar novamente"),
    (
        "The shell could not start: {}",
        "Não foi possível iniciar o shell: {}",
    ),
    (
        "↑ {} lines — Shift+End to return",
        "↑ {} linhas — Shift+End para voltar",
    ),
    (
        "Process exited — press Enter to restart",
        "Processo encerrado — Enter para reiniciar",
    ),
    ("Alt+click: {}", "Alt+clique: {}"),
    (
        "Alt+click: open in the external terminal",
        "Alt+clique: abrir no terminal externo",
    ),
    ("Terminal options", "Opções do terminal"),
    ("Built-in terminal", "Terminal integrado"),
    ("Shell", "Shell"),
    (
        "Program and arguments. Empty: your login shell (PowerShell on Windows). Takes effect in new terminals.",
        "Programa e argumentos. Vazio: o seu shell de login (PowerShell no Windows). Vale para os próximos terminais.",
    ),
    ("Font size", "Tamanho da fonte"),
    ("Scrollback lines", "Linhas de histórico"),
    (
        "The toolbar's Terminal button opens the external terminal (Alt+click: the built-in one)",
        "O botão Terminal da barra de ferramentas abre o terminal externo (Alt+clique: o integrado)",
    ),
];
