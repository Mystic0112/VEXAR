# VEXAR

Coach de voz para League of Legends no Windows. Durante a partida, o VEXAR consulta o Live Client local e toca avisos de objetivos, abates, itens e dicas. A bandeja dá acesso rápido ao coach. Use `--minimizado` para iniciar pela bandeja. A opção **Iniciar com o Windows** é controlada pelo registro da sua conta e só muda quando você altera o interruptor.

## Compilar

Com Rust estável, as ferramentas de compilação C++ do Visual Studio e o Windows SDK instalados, rode `cargo build --release -p vexar` na raiz. O executável fica em `target\release\vexar.exe`.

## Release portátil para Windows x64

Em uma máquina com as ferramentas de compilação e as dependências do Cargo já em cache, rode `powershell -NoProfile -File .\scripts\release.ps1`. O script compila com CRT estático e gera `dist\VEXAR-<versão>-windows-x64.exe` e `dist\SHA256SUMS.txt`. O executável roda sem instalar o Visual C++ Redistributable.

Coloque suas pastas `vozes` e `dados` ao lado do executável. Uma pasta existente indicada no TOML tem prioridade. Ao mover o programa, se um caminho configurado ficar indisponível, o VEXAR usa a pasta padrão encontrada, quando ela existe. Sem pacotes de voz, o app abre e mostra na faixa de erro onde colocá-los.

## Vozes e dados locais

O usuário fornece os próprios pacotes `padrao.pak`, `roberta.pak` e `fun.pak`, além de `textos.json` e `champions.json`. Em `%APPDATA%\Vexar\config.toml`, aponte para as pastas locais:

```toml
pasta_vozes = 'D:\VEXAR-dados\vozes'
pasta_dados = 'D:\VEXAR-dados\dados'
```

Caminhos relativos partem da pasta do TOML. Ao encontrar uma configuração inválida, o VEXAR inicia com os padrões e mostra o erro. O log limitado a 64 KiB fica em `%APPDATA%\Vexar\vexar.log`.

## Avisos de selva e picos

`champion-metadata.json` é opcional e fica em `pasta_dados`. Sem ele, os avisos de gank usam 195 s como referência e os avisos de pico por campeão ficam desativados. O intervalo de avistamento do jungler pode ser ajustado em `[cooldowns]` com `jungle_spotted = 20`, em segundos.

### Cadência de voz

A fila usa a validade e o cooldown de cada grupo no relógio monotônico. O intervalo global continua configurável. Um avistamento, recall urgente ou alerta de vida baixa para Barreira ou Anjo Guardião pode cortar uma dica em andamento, depois que o player confirmar o encerramento da reprodução anterior. A dica cortada sai da fila.

Para simular as cinco rotas por 30 minutos e ver a contagem por categoria, rode `cargo run -p vexar-core --example simular -- --rotas`. A simulação usa 2,4 s por fala e verifica os clipes quando os pacotes locais estão disponíveis.

`itens.json` é opcional em `pasta_dados`. Cada chave é um ID de item e aceita `chave_voz` (slug do clipe em `item.*`), `custo` (preço total) e `bota` (booleano). Esses dados permitem anunciar itens do plano, detectar orçamento suficiente e verificar o inventário antes de sugerir botas.

## Escopo atual

Na seleção de campeão, o VEXAR lê o cliente local para anunciar a rota, a vez de escolher e sugestões baseadas nos campeões travados e nos metadados disponíveis. Se o lockfile não estiver no caminho configurado, procura a instalação no catálogo local da Riot em ProgramData.

O VEXAR deixa confirmações, bans, picks e runas a cargo do jogador. Histórico de bans, winrates, vereditos remotos, builds remotas, overlay e captura do minimapa ficam fora do escopo.
