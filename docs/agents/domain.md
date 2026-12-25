# Domain-Docs

Wie die Engineering-Skills die Domänen-Dokumentation dieses Repos beim
Erkunden der Codebasis konsumieren sollen.

## Vor dem Erkunden lesen

- **`CONTEXT.md`** an der Repo-Wurzel
- **`docs/adr/`** — die ADRs lesen, die den Bereich berühren, in dem gearbeitet wird.

Fehlt eine dieser Dateien, **stillschweigend weitermachen**. Ihr Fehlen nicht
anmerken und nicht vorab vorschlagen, sie anzulegen. Der Skill
`/domain-modeling` (erreicht über `/grill-with-docs` und
`/improve-codebase-architecture`) legt sie lazy an, sobald Begriffe oder
Entscheidungen tatsächlich geklärt werden.

## Dateistruktur

Dieses Repo hat genau einen Kontext. Sobald es die Dateien gibt, liegen sie so:

```
/
├── CONTEXT.md
└── docs/adr/
    └── NNNN-<titel>.md
```

## Das Vokabular des Glossars verwenden

Wenn eine Ausgabe einen Domänenbegriff nennt (in einem Issue-Titel, einem
Refactoring-Vorschlag, einer Hypothese, einem Testnamen), den Begriff so
verwenden, wie er in `CONTEXT.md` definiert ist. Nicht auf Synonyme
ausweichen, die das Glossar ausdrücklich vermeidet.

Fehlt der benötigte Begriff im Glossar, ist das ein Signal — entweder wird
gerade Sprache erfunden, die das Projekt nicht verwendet (überdenken), oder es
gibt eine echte Lücke (für `/domain-modeling` notieren).

## ADR-Konflikte benennen

Widerspricht eine Ausgabe einem bestehenden ADR, das explizit benennen statt
stillschweigend zu übergehen:

> _Widerspricht ADR-0007 (event-sourced orders) — aber ein Wiederaufrollen lohnt, weil …_
