---
translated_from: {source: ../README.md, sha256: 2fba94afd3d800fa5bc07139b74ca5422693d2b4d004886f82303d1fe5620667, lang: de}
---

# aoex — der Executor der AO-Familie (`aoex`)

**Ein Einstiegspunkt für die ganze Familie: `aoex <verb> [args…]`.** `aoex`
ist ein Dispatcher im Stil von kubectl — er löst das Kommando zu einem Plugin-Binary `aoex-<verb>`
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

- **CLI** — das Binary `aoex`: `aoex <verb> …` verteilt; `aoex list
  plugins` zeigt gefundene und bekannte Kommandos; `aoex plugin path <verb>`
  gibt das aufgelöste Binary aus. Der Agentenmodus (JSON-Hilfe/-Ausgabe) wird
  über die gemeinsamen Konventionen von `base-cli-common` automatisch erkannt. Die
  Provider-Form (D17): `aoex <family> prvd …` wird
  vor dem Verteilen zu `aoex-prvd <family> …` umgeschrieben — die
  Provider der Familie, eine Implementierung (`aoex-prvd`); eine Familie, die wie ein
  prvd-Kommando heißt (`list`, `check`, …), wird abgelehnt.
- **Umbenannte Familien** — eine umbenannte Familie wird unter ihrem alten Namen abgelehnt
  (Exit 2, „renamed to <new>“), mit dem neuen Kommando; nichts läuft. Die
  alten Namen:
  - `dvop` (jetzt `sdlc`)
- **Bestandskommandos** — `aoex install --family <family>
  [--category <category>]`, und `uninstall`, `update`, `verify`, `rebuild`, `build` auf dieselbe Weise:
  `aoex install --family prot` führt die Karte `install` der Familie sdlc aus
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
  **Mehrere Familien in einem Aufruf**: `aoex install --family pkgm --family prot --family wfen [--category <category>]` — oder
  `aoex install --all true`; eine Karte pro Familie in Abhängigkeitsreihenfolge
  (`family-deps.yaml`, umgekehrt für `uninstall`), Halt beim ersten
  Fehler, außer bei `--keep-going true`, mit einer Zusammenfassungszeile (ok / failed / not
  run). Jede Familie bringt weiterhin ihre eigene Hülle mit (`--install-deps`
  des Treibers, Vorgabe true).
  **Die frühere Form** — die Familie und die Kategorie als Positionswörter, ein Schalter
  ohne seinen Wert — wird mit einer Meldung abgelehnt, die die heutige
  Form nennt (`specs/run/cli/former.yaml`).
- **Die Kommandos des Installationsmoduls** — `aoex families …` und `aoex licence …`
  führen `aoex-sdlc families|licence …` aus (die Familie sdlc), ebenso die
  Installationsprüfung von `aoex install` und die Installation bei Bedarf einer Familie,
  die nicht installiert ist (`aoex-sdlc check admission | install on-demand`).
- **Die Router-Kommandos jeder Familie** — `aoex <family> list | show | open | delete results` und `set | get policy` werden vom gemeinsamen Router des Familien-Binarys beantwortet (clap `command_spec`), daher reicht `aoex` sie wie jeden Aufruf weiter. Die Benchmarks gehören der Familie bnch: `aoex bnch run --benchmark <name> --family <family>`, `aoex bnch list`.
- **Bibliothek** — das Crate `aoex` stellt die Auflösungs-API bereit
  (`resolve`, `Env`, `Source`, `list_plugins`, `WELL_KNOWN_PLUGINS`), damit ein
  Produkt einen eigenen **verschachtelten** Dispatcher bauen kann (zum Beispiel
  `aoex-disc-dispatch` von `ao-disc`).

## Auflösungsreihenfolge

`aoex <verb>` sucht nach `aoex-<verb>` (`.exe` unter Windows); der erste Treffer gewinnt:

1. **`$AO_PLUGIN_DIR/aoex-<verb>`** — Überschreibung per Umgebung (Entwicklung/Test).
2. **Installationsverzeichnis der Plattform** — `/opt/ao/bin` (Linux/macOS) /
   `%ProgramFiles%\AOmation\AO\bin` (Windows).
3. **Das eigene Verzeichnis des laufenden `aoex`** — im Stil von kubectl „neben mir
   suchen“ (so findet `./target/debug/aoex wfen` die Datei `./target/debug/aoex-wfen`).
4. **`$PATH`.**

## Suiten

Die Kommandos einer Suite sind die Vereinigung der Kommandos ihrer Mitglieder — ihrer Produkte, Substrate und Werkzeuge —, gruppiert nach Aufgabe (Nutzer 2026-12-04):

- Die Mitglieder: die Familien, deren `suite` in `REPOS.toml` die Suite nennt, die Substrate, die Operationen davon sind, die Suite selbst, wenn sie ein eigenes Kommando hat (vift, acds), und die Mitglieder, die `op/ao/specs/catalogs/suites.yaml` mit dem Grund ihrer Zugehörigkeit listet.
- `aoex <suite>` (auch `help`, `--help`) zeigt die Mitglieder — installiert oder nicht, mit `aoex install --family <member>` für eines, das es nicht ist —, dann jede Gruppe (die Aufgabe: bei mobs watch, investigate, alert, report, configure) mit den Kommandos jedes Mitglieds darin.
- `aoex <suite> --output json` ist dieselbe Auflistung als JSON; das GUI-Fenster der Suite liest sie.
- `aoex <suite> <member> <command> …` führt immer das Kommando des Mitglieds aus.
- `aoex <suite> <command> …` führt das eine Mitglied aus, das das Kommando hat; das eigene Kommando der Suite kommt zuerst; das längste Kommando entscheidet.
- Ein Kommando, das zwei Mitglieder haben, wird abgelehnt, und beide Formen werden genannt (`aoex mobs moni get policy …` oder `aoex mobs ntfr get policy …`).
- Ein Kommando eines Mitglieds, das nicht installiert ist, wird mit diesem Mitglied und seinem Installationskommando abgelehnt.
- Die beiden Satzstellungen (`aoex vift vm start …`) und der andere Numerus des Objekts gehen an das Produkt, dessen Spezifikation das Kommando hat.
- Einer Suite in der Suite wird bis zu ihren Produkten nach unten gefolgt.
- Kommandos eines Mitglieds, die keine Gruppe aufnimmt, werden unter „Other“ gezeigt: Nichts geht verloren; die Prüfung check-suites hält diese Liste leer.
- `aoex <suite> list products` (oder `products list`) ist das Router-Kommando jeder Suite: die Mitgliedsprodukte der Suite — mit ihrem Kurztext, ihrer Edition, ihrer Klasse, installiert oder nicht und der Version, ihren Daemons, ihrer Dashboard-Gesundheit und ihrem GUI-Port; `--json` für ein Programm. Der GUI-Daemon beantwortet es (`aoex guip list products --suite <suite>`).
- Eine Suite hat keine Benchmark-Kommandos: Die Benchmarks gehören der Familie bnch (`aoex bnch run | list --family <product>`).
- Die Gruppierung wird von `fndn_prim::suites` berechnet, ein Leser für aoex, die GUI und die Prüfung.

## Aufbau

Der Aufbau folgt [`../ao/LAYOUT-conventions.md`](../ao/LAYOUT-conventions.md).
Art: **Executor** — daher trägt es nur ein minimales `specs/deploy/docker/`-Image
(das Dispatcher-Binary) und kein eingechecktes `man/`: Der Dispatcher parst argv
von Hand (im Stil von kubectl), daher gibt es keinen clap-Kommandobaum, den `clap_mangen`
darstellen könnte.

```
ao-aoex/
├── Cargo.toml         single-crate workspace
├── Makefile           build / test / install / fmt / clippy / examples
├── src/lib.rs         resolution API (resolve / Env / Source / list_plugins)
├── src/bin/aoex.rs   the aoex dispatcher binary
├── tests/dispatch.rs  integration tests (temp plugin binaries)
├── deploy/
│   └── docker/Dockerfile  minimal dispatcher-binary image
├── scripts/
│   ├── install.sh     install the aoex binary → $PREFIX/bin
│   └── install-bin.sh install a prebuilt aoex binary → $PREFIX/bin
└── specs/example/
    └── 01-dispatch-introspect.sh   standalone dispatcher commands (smoke test)
```

## Abhängigkeiten / Abhängige

Dieses Repo (der Executor der AO-Familie — `aoex` verteilt die CLI jeder Familie,
ist aber selbst keine Produktfamilie) steht in zwei Abhängigkeitsgraphen.
Kantenkonvention in beiden: Eine Kante zeigt von der Abhängigkeit → zum Abhängigen, daher sind
Abhängigkeiten eingehende Nachbarn und Abhängige ausgehende Nachbarn.

**Der Rust-Graph** — Repos (Familien), die die Crates der anderen per
Git-Tag importieren:

- **rust-dependencies:** nur `ao-base` — `base-cli-common` (gemeinsame
  CLI-Konventionen für Agentenmodus / JSON-Hilfe). Keine Produkt- oder Domänen-
  abhängigkeiten.
- **rust-dependents:** `ao-disc` (die Familie `disc` — ihre Plugin-
  Crates nutzen die Auflösungs-API, um einen verschachtelten Dispatcher pro Produkt
  zu bauen).

Nicht als Knoten Teil des Workflow-Graphen — jede Kante `aoex <verb> …`
in diesem Graphen läuft *durch* diesen Dispatcher; das Repo selbst
ist nur über den Rust-Graphen eingebunden.

## Bauen / Testen

```sh
cargo build --workspace
cargo test  --workspace
```

## Polyrepo-Integration

WIE der Rust-Graph oben mechanisch verdrahtet ist: `ao-aoex` löst
`base-cli-common` aus `ao-base` per Git-Tag auf; ein von Git ignoriertes
`[patch]` in `.cargo/config.toml` leitet es für die gemeinsame Entwicklung auf den
Arbeits-Checkout `../base` um (eigenständige Klone holen den
Tag). Der Executor ist ein eigenes Repo statt eines Binarys, das in einer
Bibliothek vergraben ist.

## Diagramme

- Jedes Bild unten wird von `aoex diag` aus einer Quelle erzeugt, die AO hält — nie von Hand gezeichnet; `aoex diag export --docs` auf dieser Seite zeichnet sie neu, und die Flotten-Prüfung check-doc-diagrams schlägt bei einem veralteten Bild fehl.
- Die Begriffe: Ein DAG (gerichteter azyklischer Graph) hat Pfeile in eine Richtung und keinen Pfad, der zurückkommt — eine Karte, eine Build-Reihenfolge, eine Kette; ein DG (gerichteter Graph) darf einen haben — die Bedarfe der Familien, ein Netzwerk, ein Zustandsautomat.

- Als UML-Komponente: was es nutzt, wer es nutzt, die Daemons, die es ausliefert.

<!-- diag:view uml_component_aoex -->
![UML: aoex — Komponenten](docs/diagrams/types/uml_component_aoex.svg)
