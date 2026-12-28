---
translated_from: {source: ../README.md, sha256: 0eaf6e895dfa959222827dda6b8fcd208a65d7d11a90894585e725d36b60fe0b, lang: de}
---

# aoex — der Executor der AO-Familie (`aoex`)

**Ein Einstiegspunkt für die ganze Familie: `aoex <family> [args…]`.** `aoex`
ist ein Dispatcher im Stil von kubectl — er löst die Familie zu ihrem Plugin-Binary `aoex-<family>`
auf und führt es aus, wobei die übrigen Argumente unverändert
durchgereicht werden — als Kindprozess, der SIGTERM/SIGINT/SIGHUP erhält, die an
`aoex` gesendet werden, und unter Linux mit `aoex` stirbt (PR_SET_PDEATHSIG). Das Beenden von
`aoex` lässt also nie ein Kommando einer Familie weiterlaufen. Er trägt **keine Produktabhängigkeiten**: Die Kommandos (`obsv`,
`wfen`, `pkgm`, `disc`, `extr`, …) sind eigene Binaries, die auf der Platte gefunden werden,
daher muss der Executor nie von einem Produkt wissen oder gegen eines kompiliert werden.
Das ist das Rückgrat der AO-Familie — `ao` ist die Familie, `aoex` ist das, womit
Sie sie steuern.

> **Substrat · Plattform** · Oberflächen: **CLI** (`aoex`) + **Bibliothek**

## Oberflächen

- **CLI** — das Binary `aoex`: `aoex <family> …` verteilt; `aoex list
  plugins` zeigt gefundene und bekannte Kommandos; `aoex plugin path <family>`
  gibt das aufgelöste Binary aus. Der Agentenmodus (JSON-Hilfe/-Ausgabe) wird
  über die gemeinsamen Konventionen von `base-cli-common` automatisch erkannt. Die
  Provider-Form (D17): `aoex <family> prvd …` wird
  vor dem Verteilen zu `aoex-prvd <family> …` umgeschrieben — die
  Provider der Familie, eine Implementierung (`aoex-prvd`); eine Familie, die wie ein
  prvd-Kommando heißt (`list`, `check`, …), wird abgelehnt.
- **Umbenannte Familien** — eine umbenannte Familie wird unter ihrem alten Namen abgelehnt
  (Exit 2, „renamed to <new>“), mit dem neuen Kommando; nichts läuft. Die
  alten Namen:
  - `dvop` (jetzt `sdlc`), `user` (jetzt `usrm`), `fgui` (jetzt `guip`), `pkmg` (jetzt `pkgm`), `ctnr` (jetzt `pkct`), `uars` und `idas` (jetzt `iams`)
  - eine zuletzt umbenannte Familie läuft noch unter ihrem alten Namen, mit einem Hinweis, der den neuen nennt
- **Bestandskommandos** — `aoex <family> install [--category <category>]` und
  `aoex <family> uninstall`; `aoex update --family <family>`, und `verify`, `rebuild`, `build` auf dieselbe Weise:
  `aoex prot install` führt die Karte `install` der Familie sdlc aus
  (`specs/run/wf/base/install.yaml`, gefunden unter `$AO_HOME/sdlc`, sonst
  `$AO_FLEET_ROOT/sdlc`),
  und zwar über die Workflow-Engine — `aoex wfen
  workflow run --file <card> --param FAMILY=prot --param
  DEPLOY_CATEGORY=host` —, sodass der Lauf wie jeder Engine-Lauf festgehalten wird;
  die Karte ruft den Deploy-Treiber der Familie auf. `--category` nennt die
  Deploy-Kategorie (Vorgabe `host`), `--component` eine Komponente davon
  (für mehrere wiederholt); die eigenen Optionen des Treibers kommen zuletzt und werden weitergereicht.
  Die Familie muss eine aus
  dem Register der Flotte sein (`REPOS.toml`; ausgemusterte und eingebettete Familien sind
  nicht installierbar). **`aoex install --family ao` wird abgelehnt** (Exit 2): Die
  Plattformfamilie wird aus ihrem Checkout installiert, mit der Form des Treibers
  mit der Aktion zuerst, `scripts/aoex.sh install ao` — die jede
  Familie annimmt, ao eingeschlossen. Keine Familie darf wie ein Bestandskommando heißen (ein
  Test prüft es, wie er die prvd-Kommandos prüft).
  **Eine Familie, drei gleiche Formen**: `aoex prot install` = `aoex install prot` =
  `aoex install --family prot`, und ebenso für `uninstall`. Sie sind ein Aufruf, mit
  denselben Optionen: Das Recht, die Freigabe und der festgehaltene Lauf sind dieselben.
  Für eine Familie die erste Form, für mehrere `--family` wiederholt, für alle Familien `--all true`.
  Die Familien `sdlc` und `prvd` haben selbst Kommandos mit diesen Namen und werden daher nur mit `--family` genannt.
  `update`, `verify`, `rebuild` und `build` nehmen immer `--family`: `aoex <family> verify` kann
  ein Kommando der Familie selbst sein.
  **Mehrere Familien in einem Aufruf**: `aoex install --family pkgm --family prot --family wfen [--category <category>]` — oder
  `aoex install --all true`; eine Karte pro Familie in Abhängigkeitsreihenfolge
  (`family-deps.yaml`, umgekehrt für `uninstall`), Halt beim ersten
  Fehler, außer bei `--keep-going true`, mit einer Zusammenfassungszeile (ok / failed / not
  run). Jede Familie bringt weiterhin ihre eigene Hülle mit (`--install-deps`
  des Treibers, Vorgabe true).
  **Die frühere Form** — mehrere Familien oder die Kategorie als Positionswörter, ein Schalter
  ohne seinen Wert — wird mit einer Meldung abgelehnt, die die heutige
  Form nennt (`specs/run/cli/former.yaml`).
- **Die Kommandos des Installationsmoduls** — `aoex families …` und `aoex licence …`
  führen `aoex-sdlc families|licence …` aus (die Familie sdlc), ebenso die
  Installationsprüfung von `aoex install` und die Installation bei Bedarf einer Familie,
  die nicht installiert ist (`aoex-sdlc check admission | install on-demand`).
- **Die Router-Kommandos jeder Familie** — `aoex <family> list | show | open | delete results` und `set | get policy` werden vom gemeinsamen Router des Familien-Binarys beantwortet (clap `command_spec`), daher reicht `aoex` sie wie jeden Aufruf weiter. Die Benchmarks gehören der Familie bnch: `aoex bnch run --benchmark <name> --family <family>`, `aoex bnch list`.
- **Der MCP-Server** — `aoex mcp serve [--transport stdio|http]` startet `ao-mcp`
  (Crate `mcp/`, neben `aoex` installiert): ein MCP-Server für jede Familie, die
  Kommandos der installierten Familien als Werkzeuge nach den Rechten des Aufrufers; lesende
  Kommandos in der Vorgabe, ändernde nur mit der Einstellung `aoex.mcp.changes = allow`
  und dann immer zuerst als Probelauf; HTTP nur über TLS und für angemeldete
  Sitzungen. `aoex mcp list tools` zeigt, was der Aufrufer sähe
  ([`docs/md/mcp.md`](docs/md/mcp.md)).
- **Bibliothek** — das Crate `aoex` stellt die Auflösungs-API bereit
  (`resolve`, `Env`, `Source`, `list_plugins`, `WELL_KNOWN_PLUGINS`), damit ein
  Produkt einen eigenen **verschachtelten** Dispatcher bauen kann.

## Abfrage

- `aoex --query <expression> <family> <command> …` verlangt von der Familie JSON (`AO_OUTPUT=json`), liest, was sie ausgibt — ein JSON-Dokument oder JSON-Zeilen als deren Liste —, und gibt als JSON in einer Zeile aus, was der Ausdruck auswählt: für jede Familie zugleich, über den Dispatcher.
- Der Ausdruck ist eine Teilmenge von JMESPath (der Sprache von `az --query` und `aws --query`): `a.b.c`, `"quoted"`, `@`, `[0]`, `[-1]`, `[*]`, `[]` (flach machen), `*` (Werte eines Objekts), `[?cond]` (Filter), `[a, b]`, `{x: a, y: b}`, `|` (beendet eine Projektion).
- Bedingungen: `==`, `!=`, `<`, `<=`, `>`, `>=`, `&&`, `||`, `!`, `( )`; Literale `'text'`, `` `json` ``, Zahlen.
- Funktionen: `length`, `keys`, `values`, `sort`, `join`, `contains`, `starts_with`, `max`, `min`, `sum`, `to_string`.
- Ein Ausdruck, der sich nicht lesen lässt, ist Exit 2, bevor etwas läuft; die Ausgabe eines fehlgeschlagenen Kommandos wird unverändert mit seinem Exit-Code ausgegeben; eine Ausgabe, die kein JSON ist, ist Exit 1.
- Beispiel: `aoex --query "jobs[?state=='running'].id" prot list jobs`.

## Vervollständigung in der Shell

- `aoex completion bash|zsh|fish|powershell` schreibt das Skript für die Tab-Vervollständigung der Shell auf stdout.
- bash: `source <(aoex completion bash)`, oder die Ausgabe gespeichert als `/etc/bash_completion.d/aoex`.
- zsh: `source <(aoex completion zsh)`, oder gespeichert als `_aoex` in `$fpath`.
- fish: `aoex completion fish > ~/.config/fish/completions/aoex.fish`.
- PowerShell: `aoex completion powershell | Out-String | Invoke-Expression`, oder die Ausgabe in `$PROFILE`.
- Das Skript übergibt die getippten Wörter an das verborgene `aoex __complete <words…>`, das einen Kandidaten pro Zeile ausgibt.
- Das erste Wort: die eigenen Kommandos von aoex und jede Familie, die der Dispatcher auflöst (und die mitgelieferten bekannten Namen).
- Die eigenen Kommandos von aoex vervollständigen ihre Wörter: `list plugins`, `plugin list|path <family>`, `completion <shell>`, die Flags der Bestandskommandos, die Familie nach `install` und `uninstall`, einen Wert von `--family`, einen Wert von `--category`.
- Eine Familie vervollständigt aus ihrer eigenen Kommandozeile, gelesen aus dem verborgenen `gen-specs-cli` des Binarys (dieselbe Stelle, die `--ask` liest): ihre Kommandowörter, dann ihre Flags, nach einem Flag dessen Aufzählung.
- Die Kommandozeile der Familie wird je Version des Binarys (Größe und Änderungszeit) in `$AO_HOME/cache/completion/<family>-<size>-<mtime>.yaml` zwischengespeichert; ein neues Binary ersetzt die alte Datei.
- Die Vervollständigung führt nie ein Kommando einer Familie aus; eine Familie, die sich nicht selbst beschreibt, vervollständigt nichts, und die Shell weicht auf Dateinamen aus.

## Meinten Sie

- Eine Familie, die sich weder auflösen noch bei Bedarf installieren lässt, ist weiterhin Exit 127 mit den durchsuchten Orten, und die Zeile darunter nennt die nächsten Familien und aoex-Kommandos: `did you mean `aoex prot`?`.
- Ein Kommando einer Familie, das als Aufruffehler (Exit 2) an einem Kommandowort scheitert, das ihr Kommandobaum nicht kennt, bekommt eine Zeile mit den nächsten Wörtern dieser Ebene: `did you mean `aoex demo list accounts`?`; der eigene Fehler der Familie bleibt darüber stehen.
- Der Kommandobaum ist der der Familie (ihr `gen-specs-cli`, der Zwischenspeicher der Vervollständigung).
- Nah: der Abstand nach Optimal String Alignment (zwei vertauschte Nachbarn zählen eins) höchstens 1 bei einem Wort bis drei Buchstaben, höchstens 2 bei einem längeren, oder das Wort ist ein Anfang von mindestens drei Buchstaben; höchstens drei Namen, der nächste zuerst.
- JSON-Fehler (Agentenmodus, `AO_ERRORS=json`) bekommen keine Zeile in Prosa.

## Unversehrtheit der Plugins

- `aoex plugin record [--family <family>]… [--dry-run true]` schreibt den SHA-256-Digest jedes auflösbaren Familien-Binarys — oder der genannten, zusammengeführt mit den schon festgehaltenen — nach `$AO_HOME/config/aoex/plugins.sha256`, je eine Zeile `<hex>  aoex-<family>` (das Format von `sha256sum`).
- `aoex plugin verify [--family <family>]… [--strict true]` gibt eine Zeile pro Plugin aus: Name, `ok` · `changed` · `unrecorded` · `missing`, Pfad; Exit 1, wenn eines geändert ist, oder mit `--strict true` nicht festgehalten. Eine Zeile auf stderr zählt sie (`84 plugin(s): 84 ok, 0 changed, 0 unrecorded, 0 missing`). Wurde kein Programm mit einem festgehaltenen Digest verglichen — es ist nichts festgehalten —, sagt es `NOTHING IS VERIFIED` und endet mit Exit 1: eine Prüfung, die nichts geprüft hat, ist kein Erfolg; `aoex plugin record` hält die Digests fest.
- Die Einstellung `aoex.plugins.verify` (`AO_AOEX_PLUGINS_VERIFY`, oder `$AO_HOME/config/aoex/plugins.env`): `command` (Vorgabe — nur `aoex plugin verify` prüft) oder `dispatch` (jeder Aufruf prüft zuerst das Binary der Familie; ein geändertes wird abgelehnt, Exit 126; ein nicht festgehaltenes läuft).
- Mit der Vorgabe wird beim Aufruf nichts geprüft.

## Suche im Katalog

- `aoex families search <word>… [--class suite|product|substrate|commons|utility] [--output json]` listet die installierbaren Familien des Flottenregisters (`REPOS.toml`, ohne ausgemusterte, eingebettete und Werkzeuge der Flotte), deren Name, Kurzname, Beschreibung, Suite, Klasse, Edition oder Art jedes Wort enthält, ohne Rücksicht auf Groß- und Kleinschreibung.
- Eine Zeile pro Familie: Name, Klasse, Edition, Suite, `installed` oder `-`, Beschreibung; `--output json` (oder der Agentenmodus) gibt dasselbe als JSON-Liste.
- `aoex <family> install` installiert einen Treffer; die übrigen Kommandos von `aoex families` bleiben die des Installationsmoduls (sdlc).

## Aliasse des Benutzers

- `aoex alias set <name> --command "<family> <command> …"` hält eine Kommandozeile unter einem kurzen Namen für das Konto fest; `aoex <name> [more words]` führt `aoex <command> [more words]` aus.
- Die Aliasse sind Vorlieben des Kontos (cfgs: `$AO_DATA/ao/guip-prefs/<account>.json`, Schlüssel `aoex.aliases`, Modus 0600); das Konto ist das der Sitzung, oder in einem Bestand ohne Konten der Benutzer des Betriebssystems.
- Ein Alias verdeckt nie etwas: `set` lehnt die eigenen Kommandos von aoex ab, eine Familie, die der Dispatcher auflöst oder dem Namen nach kennt, und jede Familie des Registers; beim Aufruf gewinnt eine auflösbare Familie gegen einen gleichnamigen Alias.
- Ein Alias wird einmal ersetzt: Einem Alias in einem Alias wird nicht gefolgt.
- `aoex alias list`, `aoex alias delete <name>`; jede Änderung nimmt `--dry-run true` an.

## Benannte Kontexte

- Ein Kontext benennt zusammen einen Bestand (`AO_HOME`), seine Daten (`AO_DATA`), eine Sitzungsdatei (`AO_SESSION_FILE`) und eine Flottenwurzel (`AO_FLEET_ROOT`) — wie die Kontexte von kubectl und die AWS-Profile.
- Jeder ist eine Datei `<name>.env` (Modus 0600) in `AO_CONTEXTS_DIR`, sonst in `~/.ao/contexts` — pro Person, neben der Sitzungsdatei der Kommandozeile `~/.ao/session`.
- Den aktuellen Kontext nennt dort die Datei `current`, oder `AO_CONTEXT=<name>` für einen Aufruf (`AO_CONTEXT=none`: keiner).
- Bei jedem Aufruf setzt der Dispatcher die Schlüssel des aktuellen Kontexts, die die Umgebung nicht hat — ein Wert der Umgebung gewinnt —, bevor er die `config/ao.env` des Bestands liest; ein Plugin sieht diesen Bestand, seine Daten und seine Sitzung.
- `aoex context list` (der aktuelle mit `*`), `aoex context show [<name>]` (ein Schlüssel, den die Umgebung überschreibt, wird genannt), `aoex context use <name>|none`, `aoex context add <name> --home <dir> [--data <dir>] [--session-file <file>] [--fleet-root <dir>]`, `aoex context remove <name>`.
- Jede Änderung nimmt `--dry-run true` an; der Name eines Kontexts besteht aus Buchstaben, Ziffern, `.`, `_`, `-`.

## Hinweis auf ein neueres Release

- Nach einem Kommando, einmal am Tag, an einem Terminal (stderr) und nie im Agentenmodus sagt der Dispatcher, wenn es ein neueres AO-Release als sein eigenes gibt.
- Das neueste Release ist die erste Zeile einer Datei, nie aus dem Netz gelesen: `aoex.notice.source` (`AO_AOEX_NOTICE_SOURCE`, oder `$AO_HOME/config/aoex/notice.env`), Vorgabe `$AO_HOME/config/aoex/newest-release`, geschrieben vom Rollout des Bestands oder von einem Spiegel.
- `aoex.notice.enabled` (`AO_AOEX_NOTICE_ENABLED`): `true` (Vorgabe) oder `false`.
- Der Tag, an dem es gesagt wurde, wird pro Person in `~/.ao/notice-day` gemerkt (`AO_NOTICE_STAMP`).

## Auflösungsreihenfolge

`aoex <family>` sucht nach `aoex-<family>` (`.exe` unter Windows); der erste Treffer gewinnt:

1. **`$AO_PLUGIN_DIR/aoex-<family>`** — Überschreibung per Umgebung (Entwicklung/Test).
2. **Das Installationsverzeichnis** — `$AO_HOME/bin`; ohne `AO_HOME` `/opt/ao/bin`
   (Linux/macOS) oder `%ProgramFiles%\AOmation\AO\bin` (Windows).
3. **Das eigene Verzeichnis des laufenden `aoex`** — im Stil von kubectl „neben mir
   suchen“ (so findet `./target/debug/aoex wfen` die Datei `./target/debug/aoex-wfen`).
4. **`$PATH`.**

## Suiten

Die Kommandos einer Suite sind die Vereinigung der Kommandos ihrer Mitglieder — ihrer Produkte, Substrate und Werkzeuge —, gruppiert nach Aufgabe:

- Die Mitglieder: die Familien, deren `suite` in `REPOS.toml` die Suite nennt, die Substrate, die Operationen davon sind, die Suite selbst, wenn sie ein eigenes Kommando hat (vift, acds), und die Mitglieder, die `op/ao/specs/catalogs/suites.yaml` mit dem Grund ihrer Zugehörigkeit listet.
- `aoex <suite>` (auch `help`, `--help`) zeigt die Mitglieder — installiert oder nicht, mit `aoex install --family <member>` für eines, das es nicht ist —, dann jede Gruppe (die Aufgabe: bei mobs watch, investigate, alert, report, configure) mit den Kommandos jedes Mitglieds darin.
- `aoex <suite> --output json` ist dieselbe Auflistung als JSON; das GUI-Fenster der Suite liest sie.
- `aoex <suite> <member> <command> …` führt immer das Kommando des Mitglieds aus.
- Der Name eines Mitglieds, der auch das erste Wort im Kommando eines anderen Mitglieds ist (in eams das Mitglied work und `work done`, `work history` von wlph): Sind die Wörter nach dem Namen kein Kommando des genannten Mitglieds und die Wörter mit dem Namen das Kommando genau eines anderen Mitglieds, läuft dessen Kommando (`aoex eams work done …` ist das von wlph; `aoex eams work create order …` bleibt das von work).
- `aoex <suite> <command> …` führt das eine Mitglied aus, das das Kommando hat; das eigene Kommando der Suite kommt zuerst; das längste Kommando entscheidet.
- Ein Kommando, das zwei Mitglieder haben, wird abgelehnt, und beide Formen werden genannt (`aoex mobs moni get policy …` oder `aoex mobs ntfr get policy …`).
- Ein Kommando eines Mitglieds, das nicht installiert ist, wird mit diesem Mitglied und seinem Installationskommando abgelehnt.
- Die beiden Satzstellungen (`aoex vift vm start …`) und der andere Numerus des Objekts gehen an das Produkt, dessen Spezifikation das Kommando hat.
- Einer Suite in der Suite wird bis zu ihren Produkten nach unten gefolgt.
- Kommandos eines Mitglieds, die keine Gruppe aufnimmt, werden unter „Other“ gezeigt: Nichts geht verloren; die Prüfung check-suites hält diese Liste leer.
- `aoex <suite> list products` (oder `products list`) ist das Router-Kommando jeder Suite: die Mitgliedsprodukte der Suite — mit ihrem Kurztext, ihrer Edition, ihrer Klasse, installiert oder nicht und der Version, ihren Daemons, ihrer Dashboard-Gesundheit und ihrem GUI-Port; `--json` für ein Programm. Der GUI-Daemon beantwortet es (`aoex guip list products --suite <suite>`).
- `aoex <suite> list policies` (oder `policies list`) ist ebenfalls das Router-Kommando jeder Suite: eine Sicht auf die Regeln, die jedes Mitglied hält — jedes installierte Mitglied, das `get policy` hat, beantwortet sie, ein Abschnitt pro Mitglied; `--output json` gibt ein Objekt (das Mitglied → seine Antwort); es wird nur gelesen, eine Änderung bleibt das eigene `set policy` des Mitglieds.
- Eine Suite hat keine Benchmark-Kommandos: Die Benchmarks gehören der Familie bnch (`aoex bnch run | list --family <product>`).
- Die Gruppierung wird von `fndn_prim::suites` berechnet, ein Leser für aoex, die GUI und die Prüfung.

## Plattformen

- Der Dispatcher löst Windows-Pfade und `.exe`-Namen auf; dass der Kindprozess mit dem Dispatcher stirbt (PR_SET_PDEATHSIG), gibt es nur unter Linux; die Flotte läuft auf RHEL 10.
- Noch ist kein Lauf unter Windows oder macOS aufgezeichnet; er ist als CI-Job `platforms` vorbereitet (`.github/workflows/ci.yml`, von Hand gestartet: workflow_dispatch): Bauen und `cargo test -p aoex` auf `macos-latest` und `windows-latest`, die bash-Szenarien unter macOS, das Protokoll als Artefakt `platform-run-<os>` des Laufs aufbewahrt.
- Die Integrationstests `lib/tests/dispatch.rs` und `lib/tests/signals.rs` laufen nur unter Unix; ein Windows-Lauf baut die Unit-Tests und führt sie aus.
- Ein Windows-Build braucht Abhängigkeiten, die dort bauen: `cfgs-lib` setzt Unix-Dateimodi ohne die Schranke `cfg(unix)` (`stores.rs`, `save_prefs`) — der erste Windows-Lauf nennt jede solche Stelle.

## Aufbau

Der Aufbau folgt [`../ao/LAYOUT-conventions.md`](../ao/LAYOUT-conventions.md).
Art: **Executor** — daher trägt es nur ein minimales `specs/deploy/docker/`-Image
(das Dispatcher-Binary). Der Dispatcher parst argv von Hand (im Stil von kubectl),
daher stammen seine Man-Pages (`lib/man/`) nicht aus einem clap-Kommandobaum.

```
ao-aoex/
├── Cargo.toml         workspace: lib/ (the dispatcher) and mcp/ (the MCP server ao-mcp)
├── Makefile           build / test / install / fmt / clippy / examples
├── lib/src/lib.rs     resolution API (resolve / Env / Source / list_plugins)
├── lib/src/bin/aoex.rs  the dispatcher; its parts in lib/src/bin/aoex/
├── lib/man/           the man pages
├── lib/tests/         integration tests (temp plugin binaries, signals)
├── mcp/               the MCP server
├── scripts/aoex.sh    the driver: build, test, install, verify
└── specs/             settings, command line, deploy, examples, tests
```

## Abhängigkeiten / Abhängige

Dieses Repo (der Executor der AO-Familie — `aoex` verteilt die CLI jeder Familie,
ist aber selbst keine Produktfamilie) steht in zwei Abhängigkeitsgraphen.
Kantenkonvention in beiden: Eine Kante zeigt von der Abhängigkeit → zum Abhängigen, daher sind
Abhängigkeiten eingehende Nachbarn und Abhängige ausgehende Nachbarn.

**Der Rust-Graph** — Repos (Familien), die die Crates der anderen per
Git-Tag importieren:

- **rust-dependencies:** `base` (`base-cli-common`: Agentenmodus, JSON-Hilfe),
  `clap` (`command-spec`), `cfgs` (die Schichten einer Einstellung), `fndn`
  (`fndn-prim`, `fndn-tls`) und `usrl` (die Sitzungsdatei). Keine
  Produktabhängigkeiten.
- **rust-dependents:** keine.

Nicht als Knoten Teil des Workflow-Graphen — jede Kante `aoex <family> …`
in diesem Graphen läuft *durch* diesen Dispatcher; das Repo selbst
ist nur über den Rust-Graphen eingebunden.

## Bauen / Testen

```sh
cargo build --workspace
cargo test  --workspace
```

## Polyrepo-Integration

WIE der Rust-Graph oben mechanisch verdrahtet ist: `ao-aoex` löst
seine Abhängigkeiten per Git-Tag auf; ein von Git ignoriertes
`[patch]` in `.cargo/config.toml` leitet sie für die gemeinsame Entwicklung auf die
Arbeits-Checkouts der Geschwister um (eigenständige Klone holen die
Tags). Der Executor ist ein eigenes Repo statt eines Binarys, das in einer
Bibliothek vergraben ist.

## Diagramme

- Jedes Bild unten wird von `aoex diag` aus einer Quelle erzeugt, die AO hält — nie von Hand gezeichnet; `aoex diag export --docs` auf dieser Seite zeichnet sie neu, und die Flotten-Prüfung check-doc-diagrams schlägt bei einem veralteten Bild fehl.
- Die Begriffe: Ein DAG (gerichteter azyklischer Graph) hat Pfeile in eine Richtung und keinen Pfad, der zurückkommt — eine Karte, eine Build-Reihenfolge, eine Kette; ein DG (gerichteter Graph) darf einen haben — die Bedarfe der Familien, ein Netzwerk, ein Zustandsautomat.

- Als UML-Komponente: was es nutzt, wer es nutzt, die Daemons, die es ausliefert.

<!-- diag:view uml_component_aoex -->
![UML: aoex — Komponenten](docs/diagrams/types/uml_component_aoex.svg)
