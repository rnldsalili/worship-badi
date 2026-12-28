# Translating Worship Badi

The app's own text shows in English, Filipino (fil), Spanish (es), Brazilian Portuguese (pt-BR), Korean (ko) and Indonesian (id). **Every translation was written by a machine and needs review by native speakers.** Nothing in the app or on its pages may claim otherwise.

## Where the words are

- `locales/*.yml`: everything the app shows. Each file starts with `_version: 2`. Each key is the English text in double quotes followed by `:`, then one line per language in this order: `en`, `fil`, `es`, `pt-BR`, `ko`, `id`. Each line is `  code: "text"`, quoted as JSON. Lines starting with `#` are comments and say where the words show.
- A key appears in one file only. Words used all over the app are in `common.yml`: reuse those before adding new ones.
- `assets/lproj/<code>.lproj/InfoPlist.strings`: the Mac's permission prompts and the name of the `.wbservice` file type. When the English in `scripts/bundle.sh` changes, change these too. The file type's name is also in `assets/linux/org.worshipbadi.WorshipBadi.mime.xml` and, for the installer's languages, in `scripts/windows/installer.iss`.

## Wording rules

- **The English text is the key.** A language without a line for it shows the English.
- **One English word, two meanings:** the key adds a note after `|`, as in `"Slide|transition style"`. Translate the meaning the note gives, and leave the note out.
- **Placeholders** look like `%{count}`. Every language keeps the same ones, spelled the same way, and may move them where its grammar needs them.
- **Plurals** have two keys, one for one thing and one for many (`"Imported 1 song"`, `"Imported %{count} songs"`).
- **Keyboard keys** in a sentence come from a placeholder such as `%{keys}`, which shows ⇧⌘O on a Mac and Ctrl+Shift+O elsewhere. Never type ⌘, ⌥ or ⇧ into a translation. The Sermon Listener's sentences are the exception: they only show on a Mac.
- **Mac words** ("this Mac", "Open in Preview") have a neutral twin ("this computer", "Open in PDF viewer") for Windows and Linux. Translate both.
- **Keep it short.** Spanish, Portuguese and Filipino run about 30% longer than English, and many labels sit in narrow places: library tabs, the toolbar, the slide list's LIVE and NEXT tags, Settings' sidebar, the theme editor's row labels. The stage display is read from across a room: keep its words shortest of all.
- **"CCLI"** and licence numbers stay exactly as they are.
- **Names made by the app** for something new ("Output 2", "Amazing Grace copy", "New theme") are made in the language showing at the time, and are the user's own text after that.
- **Register:** Spanish is Latin American and uses *tú*. Portuguese uses *você*. Korean uses the polite -습니다/-세요 forms. Indonesian uses *Anda*. Filipino keeps common English computer words (output, slide, library, I-save, I-delete).

## Never translated

- What the user wrote or brought in: song words and titles, theme names (the built-in themes too, which the user can edit), output and look names they typed, Bible text, service items. The theme editor's sample lyrics stand for the user's words.
- Anything the app saves or reads back: settings, file formats, section markers such as `[Chorus]`, arrangement codes such as `V1 C`, `worshipbadi://` commands, default file names (`Song usage.csv`, backups, `before-restore`).
- Log messages and error details written to the log, format names (OpenLyrics, ChordPro…) and the name Worship Badi.
- Some built-in names, such as an output's look (*Full*, *Lower third on green*, *Text only*), are translated where they show but saved in English.

## Glossary

One term per idea per language.

| English | fil | es | pt-BR | ko | id |
|---|---|---|---|---|---|
| service | serbisyo | culto | culto | 예배 | ibadah |
| slide | slide | diapositiva | slide | 슬라이드 | slide |
| song | kanta | canción | música | 곡 | lagu |
| verse (song) | berso | estrofa | estrofe | 절 | bait |
| verse (Bible) | talata | versículo | versículo | 절 | ayat |
| chorus | koro | coro | refrão | 후렴 | reff |
| lyrics | liriko | letra | letra | 가사 | lirik |
| theme | tema | tema | tema | 테마 | tema |
| output | output | salida | saída | 출력 | output |
| look (of an output) | look | aspecto | visual | 표시 방식 | preset |
| stage display | stage display | pantalla de escenario | tela de palco | 무대 화면 | layar panggung |
| Bible | Bibliya | Biblia | Bíblia | 성경 | Alkitab |
| passage | sipi | pasaje | passagem | 본문 | bacaan Alkitab |
| reference (Jn 3:16) | sanggunian | referencia | referência | 장절 | referensi |
| translation (Bible version) | bersyon | versión | versão | 역본 | versi |
| translation (of a song) | salin | traducción | tradução | 번역 | terjemahan |
| media | media | multimedia | mídia | 미디어 | media |
| live | live | en vivo | ao vivo | 라이브 | tayang |
| black (screen) | itim | negro | preto | 검은 화면 (colour: 검정) | hitam |
| clear | i-clear | limpiar | limpar | 지우기 | bersihkan |
| captions (live speech) | caption | subtítulos | legendas | 자막 | subtitel |
| Sermon Listener | Tagapakinig ng Sermon | Oyente del sermón | Ouvinte do sermão | 설교 리스너 | Pendengar Khotbah |
| library | library | biblioteca | biblioteca | 라이브러리 | pustaka |
| delete / remove | i-delete / alisin | eliminar / quitar | apagar / remover | 삭제 / 제거 | hapus / hapus |
| audience | mga tao | público | público | 회중 | jemaat |
| message (for the audience) | mensahe | mensaje | mensagem | 메시지 | pesan |
| stage message (for the band) | mensahe sa stage | mensaje al escenario | mensagem ao palco | 무대 메시지 | pesan panggung |
| overlay | overlay | superposición | sobreposição | 오버레이 | overlay |
| logo | logo | logo | logo | 로고 | logo |
| lock (the output) | i-lock / naka-lock | bloquear / bloqueada | bloquear / bloqueada | 잠금 / 잠김 | kunci / terkunci |
| test pattern | test pattern | patrón de prueba | padrão de teste | 테스트 패턴 | pola uji |
| practice (mode) | ensayo | ensayo | ensaio | 연습 | latihan |
| quick text | mabilis na teksto | texto rápido | texto rápido | 빠른 텍스트 | teks cepat |
| Media (the tab and its files) | Media | galería multimedia | galeria de mídia | 미디어 보관함 | koleksi media |
| slide show | slide show | presentación | apresentação | 슬라이드 쇼 | slideshow |
| sermon | sermon | sermón | sermão | 설교 | khotbah |
| timer | timer | temporizador | cronômetro | 타이머 | timer |
| countdown | countdown | cuenta regresiva | contagem regressiva | 카운트다운 | hitung mundur |
| ready (loaded, not yet shown) | handa | listo | pronto | 준비 | siap |
| header (service divider) | header | encabezado | cabeçalho | 머리글 | judul bagian |
| arrangement (named song order) | areglo | arreglo | arranjo | 구성 | aransemen |
| note (operator's, on an item) | tala | nota | nota | 메모 | catatan |
| run sheet | run sheet | orden del culto | roteiro do culto | 예배 순서지 | susunan acara |
| section (of a song) | bahagi | sección | seção | 섹션 | bagian |
| custom slides | custom na slide | diapositivas personalizadas | slides personalizados | 사용자 슬라이드 | slide kustom |

## Adding a language

1. Add the language's code and its own name to `LANGUAGES` in `src/i18n.rs`, and the language tags that mean it to `supported` in the same file.
2. Add a line for it to every key in every `locales/*.yml` file. The tests fail until every key has one.
3. Add it to `CFBundleLocalizations` in `scripts/bundle.sh` and write `assets/lproj/<code>.lproj/InfoPlist.strings`. Add the file type's name to the Linux mime file, and to the Windows installer if Inno Setup has the language.
4. Add a column to the glossary above.
5. Check whether gpui-kit has the language. Where it doesn't, its own built-in words show in English.
6. Say plainly that the new translation is machine-written, if it is, and ask native speakers to review it.
