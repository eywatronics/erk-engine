# Erk Engine M7 (Geliştirici araçları) Uygulama Planı

**Hedef:** Erk ile yazılmış, Erk ile çizilen bir DevTools. Host F12'ye
basınca ikinci bir pencere açılıyor. Kullanıcı o pencerede sayfanın
ağacını geziyor, sayfadan bir öğe seçiyor, stilini değiştiriyor, kutu
modelini, karenin aşama sürelerini, logları, olayları, kaynakları ve
erişilebilirlik ağacını görüyor. CSS kaynakları değişince sayfa durumunu
kaybetmeden yenileniyor (hot reload). Motor böylece kendi geliştirici
aracıyla sınanır: DevTools'un ihtiyaç duyduğu her şey, herhangi bir
host'un da kullanabileceği API'dir.

Kabul (yol haritası): F12 ile açılan DevTools, kendi uygulamasında
sayfadan bir öğe seçiyor, stilini değiştiriyor, kutu modelini ve karenin
aşama sürelerini gösteriyor. DevTools'un kendisi de Erk ile çiziliyor.

**Mimari:** [p1-contract.md](../design/p1-contract.md) §8.1 ve
[p1-embedded.md](../design/p1-embedded.md) §3 (DevTools satırları). Bunlar
değişmez:

- Önce süreç içi, ikinci pencere olarak DevTools. Motor varsayılan olarak
  hiçbir portu dinlemez.
- DevTools'a özel bir yazma yolu yoktur. Stil değişikliği sıradan bir
  değişikliktir ve artımlı yeniden stille görünür (M5.3).
- Vurgu kaplaması display list'e eklenir, belgeye değil.
- Çekirdek saat okumaz, G/Ç yapmaz. Aşama sürelerini `erk` ölçer;
  dosyaları host okur.

Bu plan sözleşmeye iki ekleme yapar:

- tek olay döngüsünde ikinci pencere (karar 2);
- denetim yüzeyinin yeni parçaları (karar 3).

**Teknoloji:** yeni crate `erk-devtools`. Arayüzü HTML ve CSS, ikiliye
gömülü; mantığı Rust ve yalnızca `erk`'in herkese açık API'sini kullanır.
Yeni bir dış bağımlılık beklenmiyor; gelirse karar olarak buraya yazılır.

## Kararlar

1. **DevTools bir host'tur.** `crates/erk-devtools`, projeden yalnızca
   `erk`'e bağımlı. Kendi penceresini ve belgesini, herhangi bir Rust
   host'u gibi `erk`'in API'siyle kurar.
   - **Neden:** yol haritası "motoru kendi geliştirici aracıyla sınar"
     diyor. DevTools'un ihtiyaç duyduğu her okuma ve yazma, `erk`'in
     herkese açık yüzeyinde durmak zorunda kalır. Orada eksik ne varsa,
     başka bir host'un aracı için de eksiktir.
   - **Muhafız (M7.2):** `erk-devtools` projeden yalnızca `erk`'e bağımlı
     (`cargo tree --depth 1`, her hedef ve özellik). `check-binding-deps.sh`
     listesine (`erk`'e bağımlı olabilenler) `erk-devtools` eklenir; liste
     yine kapalıdır.
   - **Reddedilenler:**
     - DevTools'u `erk`'in içine yazmak: iç alanlara ulaşır ve sınırı hiç
       sınamaz.
     - JS/TS ile yazmak (Node ya da Bun host'u): her Rust ve C host'una bir
       JS çalışma zamanı getirirdi.
2. **İkinci pencere: aynı olay döngüsünde bağlı pencere** (M7.0).
   - **Bugün:** winit süreçte tek olay döngüsüne izin veriyor
     (`EventLoopBuilder::build` ikinci seferde `RecreationAttempt` döner,
     ilki kapansa bile). Erk her `App` için kendi döngüsünü kuruyor, yani
     süreç ömründe tek pencere açabiliyor. p1-contract §1.2'nin "birden
     fazla pencere birden fazla `ErkApp` ile" cümlesi bugün tutmuyor.
   - **Şekil:** bir `App`, başka bir `App`'i sahiplenip bağlı pencere
     yapar (`App::attach`). Sahibin döngüsü (`run` ya da `pump`) iki
     pencereyi de sürer. Her olay pencere kimliğine göre doğru belgeye
     gider. Bağlı pencerenin callback'leri kendi `Context`'ini ve
     sahibinin `Context`'ini birlikte alır. Döngü sahibe ve bağlı
     pencereye ayrı ayrı `&mut` verir: `unsafe` ve paylaşılan durum
     (`Rc<RefCell<…>>`) gerekmez.
   - **Ömür:** bağlı pencere kapanınca sahibi sürer; sahibi kapanınca o
     da kapanır.
   - **Ekransız:** iki ekransız uygulama da bağlanabilir; sahibin `tick`'i
     bağlı uygulamayı da boyar. DevTools'un testleri buna dayanır.
   - **Reddedilenler:**
     - İş parçacığı başına bir kayıt defteri, döngünün bütün `App`'leri
       bulduğu: host'un sahip olduğu `App`'lere döngüden ulaşmak ya
       `unsafe` (`erk`'te yasak) ya da bütün `App`'i paylaşılan duruma
       çevirmek demek.
     - DevTools'u sayfanın penceresine yerleştirmek (yerleşik panel): bir
       pencerede iki belge ister, bu da M9'un kompozitör işi.
   - **C-ABI:** genel çoklu pencere bu taşta C-ABI'ye açılmaz (açık
     soru 2). Bağlamalar DevTools'u `erk_devtools_enable` ile alır
     (karar 7).
3. **Denetim yüzeyi `erk`'te, herkese açık** (M7.1). DevTools'un
   okuduğu ve yazdığı her şey:
   - **Eşleşen kurallar** (`erk-style`, Stylo'nun kural ağacından): bir
     elemanın kuralları önceliğe göre. Her kuralın seçicisi, özgüllüğü,
     kaynağı (UA, `<style>`, bağlı sayfa, `style` özniteliği; sayfa ve
     satır) ve bildirimleri. Hangi bildirimin geçersiz kılındığı da
     verilir. Bugün `erk-style` bunu dışarı vermiyor.
   - **Zorlanmış durumlar:** `:hover`, `:active`, `:focus`,
     `:focus-visible` bir eleman için zorlanır. Stil değişir, DOM
     değişmez; vurgu gibi.
   - **Seçme kipi:** açıkken işaretçi sayfaya gitmez. Hareket
     `inspect_at` ve vurgudur; tıklama seçimdir ve host'a bildirilir.
   - **Kayıtlar,** sabit boyutlu halkalar:
     - son 600 karenin aşama süreleri;
     - log (host'un ve Erk'in kendi uyarıları);
     - host'a giden olaylar;
     - kaynak istekleri (URL, tür, durum, boyut, süre);
     - kirlenme nedenleri (p2-incremental §3.3).

     Halkalar yalnızca bir gözlemci bağlıyken dolar. Bağlı değilken
     ayırma da kayıt da yoktur; test sayaçlı ayırıcıyla denetler (M4.2'nin
     yöntemi).
   - **Bugün olanlar:** `inspect_at`, `highlight`, `node_box` (kenar
     boşluğu, kenarlık ve dolgu dahil), hesaplanmış stil, son karenin
     süreleri, erişilebilirlik ağacı, öznitelikler. Bunlar olduğu gibi
     kalır.
4. **Stil düzenlemesi kaynağın metnini değiştirir** (p1-contract §8.1:
   özel yazma yolu yok).
   - `style` özniteliği `set_style_property` ile değişir.
   - `<style>` kuralı elemanın metniyle değişir.
   - Bağlı bir sayfanın kuralı, sayfanın yeni metniyle değişir (karar 5'in
     yolu). Değişiklik bellektedir; dosyaya geri yazmak host'un işidir
     (Chrome'un da varsayılanı).
   - Metin değişikliği sıradan artımlı yeniden stille görünür: yalnızca o
     sayfanın kurallarının eşleşebileceği elemanlar yeniden stillenir
     (M5.3).
   - Kuralın metindeki yerini Stylo'nun kaynak konumu verir (kuralın
     başı). Bildirimin aralığı için ya Erk kendi ayrıştırır ya da kuralı
     yeniden serileştirir; seçim M7.3'te (açık soru 3).
5. **Hot reload: izleme host'ta, yeniden uygulama Erk'te.**
   - **Erk'te:** çekirdekte G/Ç yok, kaynakların yerini de yalnızca host
     biliyor (`memory://`, kendi dosya eşlemesi). Bu yüzden Erk
     `Context::resource_changed(url)` verir. Erk kaynağı host'tan yeniden
     ister:
     - stil sayfasıysa artımlı yeniden stiller; DOM, odak, seçim ve
       alanların değerleri durur;
     - görüntüyse yeniden çözer.
   - **HTML:** belgenin kendisi değişince belge yeniden yüklenir ve host
     düğümlerini yeniden bulur. Erk'e yeni bir şey girmez (`load_html`).
     `erk-shell` bunu kendisi yapar.
   - **İzleme:** `erk-devtools` dosyadan okuyan host'lar için bir yardımcı
     verir. Verilen yolları 250 ms'de bir yoklar ve değişeni
     `resource_changed` ile bildirir. Yoklama yeni bağımlılık istemez;
     platform izleyicileri (inotify, ReadDirectoryChangesW) ayrı bir crate
     ve ayrı platform yolları demek. `erk-shell --watch` bunu kullanır.
   - **M8'le ilişki:** M8'in `erk dev`'i bunun üstüne kurulur.
6. **Yayında varsayılan kapalı.**
   - **Rust:** DevTools ayrı bir crate'tir; ona bağımlı olmayan uygulama
     onu taşımaz. Bağımlı olan da açıkça etkinleştirir:
     `erk_devtools::enable(&mut app, Options { key })`.
   - **Kirlenme nedenleri:** `erk-invalidation`'ın `inspect` özelliğinin
     arkasında kalır (yayında sıfır maliyet, p2-incremental). `erk-devtools`
     bu özelliği açar.
   - **C-ABI kütüphanesi:** dağıtılan `erk_ffi` (wheel'ler, npm paketleri)
     DevTools'u içerir mi? Bu açık soru 1; M7.6'da boyut ölçümüyle
     karara bağlanır.
7. **Açmak host'un kararı.** Host DevTools'u bir tuşa bağlar (varsayılan
   F12) ya da kendisi açıp kapatır (`toggle`). Tuş sayfadan önce yakalanır:
   DevTools açıkken F12 sayfaya gitmez.
   - **C-ABI:** `erk_devtools_enable(app, key)` ve `erk_devtools_toggle(app)`
     (M7.6, ABI 22). Her bağlama bunları sarar; kapsam muhafızı
     (`check-binding-coverage.sh`) bunu zorunlu kılıyor.
   - **`erk-shell`:** F12 açık.
8. **DevTools'un arayüzü Erk'in kendi CSS'iyle sınırlı.** DevTools'un
   sayfaları yalnızca `css-support.md`'nin "Supported" dediğini kullanır.
   Gereken ama desteklenmeyen bir özellik bir bulgudur. Ya matrise testiyle
   eklenir ya da yerine başka bir yol seçilip gerekçesi yürütme notlarına
   yazılır. Arayüz metni İngilizce, panel adları Chrome'unkiler (Elements,
   Styles, Computed, Layout, Performance, Console, Accessibility; yol
   haritasının Events ve Resources'u Chrome'da yok, adları yol
   haritasından).
9. **Büyük ağaç sanallaştırılır.** Elements paneli yalnızca görünen
   satırların düğümlerini kurar. 10 bin düğümlü bir sayfada (B1'in
   sayfası) DevTools'un kendisi M5'in artımlı yolunun bir sınavıdır
   (ölçüm B22 ve B23).
10. **Ağ yok, port yok: muhafızla.** DevTools'un getirdiği risk, yol
    haritasının "motor varsayılan olarak hiçbir portu dinlemez" kuralını
    delmek. Muhafız onunla aynı PR'da gelir (M7.2):
    `check-no-listening.sh`.
    - Workspace'in hiçbir crate'inin `src`'sinde `std::net`,
      `TcpListener`, `UdpSocket` ve `UnixListener` yok (yorumlar hariç).
    - `Cargo.lock`'ta sunucu ve soket crate'leri yok: `tokio`, `mio`,
      `hyper`, `tungstenite`, `tiny_http` ve benzerleri, gerekçeli bir
      listeye karşı. Kilit her özelliği ve hedefi çözer, yeniden
      adlandırma paket adıyla görünür; `check-no-js-engine.sh`'in
      yöntemi.
    - Kasıtlı ve eşdeğer ihlallerle denenir: başka bir yazım, `use`
      takma adı, başka bir crate, bir bağımlılığın özelliği.

    Uzak DevTools (ayrı süreç, yerel kanal) bu taşın kapsamı değil.

## Açık sorular

- **Dağıtılan kütüphanede DevTools.** Wheel'ler ve npm paketleri önceden
  derlenmiş `erk_ffi`'yi taşıyor; kullanıcı onu yeniden derleyemiyor.
  - DevTools kütüphanede olursa her bağlama F12'yi alır, ama boyut artar.
    Bugün `erk_ffi.dll` 25,3 MB, bütçesi 27,8 MB.
  - Olmazsa bağlamalarda DevTools yok, ya da ayrı bir "geliştirme"
    kütüphanesi gerekir.

  Öneri: DevTools kütüphanede, çalışma zamanında kapalı. Ölçüt: kütüphane
  en çok %10 büyür, kirlenme nedenlerinin kaydı gözlemci yokken ölçülebilir
  bir şey harcamaz (B1–B11 aynı oturumda). Aşılırsa ayrı kütüphane. M7.6'da
  ölçülür.
- **Genel çoklu pencere C-ABI'de.** Bağlı pencere (karar 2) bu taşta
  yalnızca Rust API'sinde. İki ekranlı gömülü kart (M5'in kiosk notu) ve
  bir host'un ikinci penceresi aynı ihtiyaç. C-ABI'ye açmak sahiplik
  anlamını sabitler. M8'in ABI 1.0 kararından önce mi, sonra mı?
- **`<style>` düzenlemesinde bildirimin yeri** (karar 4). Stylo kuralın
  başladığı satırı ve sütunu veriyor, bildirimlerin aralığını değil. İki
  yol var:
  - Erk kuralın metnini kendi ayrıştırır: kaynak biçimi korunur, ikinci
    bir ayrıştırıcı gelir.
  - Kuralı yeniden serileştirir: tek ayrıştırıcı kalır, ama biçim ve
    yorumlar o kuralda kaybolur.

  M7.3'te ikisi de denenir; ölçüt kaynak biçiminin korunması ve kodun
  boyutu.

  **Cevap (M7.3): Erk kuralın metnini kendi okur.** DevTools'un küçük bir
  okuyucusu (`panels/source.rs`, testleriyle ~380 satır) kuralın
  başından bloğunu bulur, bildirimleri dizgileri, yorumları, parantezleri
  ve iç içe kuralları atlayarak `;`'lerden böler; değer ayrıştırmaz,
  bildirimin geçerli olup olmadığını motorun eşleşen kuralları söyler.
  Yeniden serileştirme bir deneme testiyle denendi (commit'lenmedi):
  `margin: 0 auto; /* note */ color: #f00; /* width: 1px; */
  background: url("a;b.png") no-repeat; colr: x;` kuralı eşleşen
  bildirimlerden 14 satır longhand olarak geri geldi
  (`margin-top: 0px` … `background-clip: border-box`, `#f00` yerine
  `rgb(255, 0, 0)`), yorum, kapatılmış bildirim ve motorun almadığı
  `colr: x` kayboldu. Kapatmak (`/* … */`) zaten yorumu metinde tutmayı
  istiyor, yazılanı göstermek de shorthand'i: ikisi yeniden
  serileştirmeyle yapılamıyor, üstelik yeni metnin bloğa yazılması için
  ayraç eşleyen bir okuyucu yine gerekiyordu. Ölçütün ikisi de okuyucudan
  yana.
- **macOS.** DevTools penceresi macOS'ta elle denenemez; proje sahibinin
  makinelerinde macOS yok. Ekransız testler orada da koşar. Bağlı pencerenin
  macOS'ta elle denenmesi M8'e kalır (macOS paketleri).

## Genel kısıtlar

- **Sözleşme önce:** bağlı pencere, denetim yüzeyinin yeni parçaları,
  `resource_changed` ve `erk_devtools_*`, önce p1-contract'ta,
  gerekçesiyle. C-ABI'ye giren her şeyde ABI sürümü artar.
- **Adım başına PR**, `main`'den (`m7/...`). C-ABI'ye dokunan adımda
  `hello.c` ve `erk.h`'nin karşılaştırma testi; bağlama adımında her
  bağlamanın CI işi aynı PR'da.
- **Altın görüntü:** DevTools'un her paneli ekransız çizilip altın PNG ile
  doğrulanır. Etkileşimler ekransız tıklama ve tuşlarla sınanır; "gözle
  baktım" test değildir.
- **Yeni bağımlılık bir karardır;** GPL ailesinden hiçbiri, `deny.toml`'un
  listesinden geçer.
- **Test disiplini:** her değişiklik testle başlar; her yeni test bir
  mutasyonla, her yeni muhafız kasıtlı ve eşdeğer ihlallerle denenir.
- **Bellek:** DevTools kapalıyken uygulamanın belleği değişmez (B16 ve
  `check-memory-budget.sh` aynı kalır). Açıkken ek bellek ölçülüp
  yayımlanır.
- **M6'dan kalan açık işler bu taşın kapsamı değil:** Python'da asyncio
  (`run_async`), paket adlarının kayıtlarda alınması. Onlar M6'nın
  notlarında.

---

### M7.0: Tek döngüde ikinci pencere

- [x] p1-contract §1.2 ve §7: bağlı pencere, sahiplik, iki pencerenin
  olaylarının dağıtımı, kapanma sırası. `erk`'te `App::attach` ve bağlı
  pencerenin callback'lerinde sahibin `Context`'i.
- [x] Ekransız: sahibin `tick`'i bağlı uygulamayı da boyuyor; bağlı
  uygulamaya tıklama yalnızca onun belgesine gidiyor.
- [x] Pencere testi (`crates/erk/tests/window.rs`, Linux Xvfb ve Windows):
  - iki pencere açılıyor ve ikisi de ilk karesini çiziyor;
  - gerçek bir tıklama tıklanan pencerenin belgesine gidiyor;
  - bağlı pencere kapanınca sahibi sürüyor;
  - sahibi kapanınca ikisi de kapanıyor ve `run` dönüyor;
  - `pump` iki pencereyi de sürüyor.
- [x] Bir pencereli uygulama aynı: B1–B11 ve M6.4'ün döngü ölçümü
  (boştaki CPU, tıklamadan callback'e) değişmiyor (yürütme notlarında).

### M7.1: Denetim yüzeyi

- [x] Eşleşen kurallar: `erk-style` kural ağacını kaynak konumuyla veriyor;
  `erk`'te `Context::matched_rules(node)`. Test: bir sayfada UA,
  `<style>` ve `style` özniteliğinden gelen kurallar doğru sırada,
  geçersiz kılınanlar işaretli (bağlı sayfa: yürütme notlarında, M7.1). Yazar kurallarında kâhin Chrome:
  referans testinin yöntemiyle (`--dump-dom` ve sayfaya eklenen betik)
  `document.styleSheets`'in kuralları `element.matches` ile süzülüyor. UA
  kuralları bu kâhinin dışında kalıyor.
- [x] Zorlanmış durumlar: `:hover` zorlanınca hesaplanmış stil, işaretçi
  gerçekten elemanın üstündeyken olanla aynı (ekransız bir işaretçi
  hareketi, `erk_app_input`).
  DOM değişmiyor; `:hover`'ı soran seçicilerin elemanları dışında kimse
  yeniden stillenmiyor (artımlı yol, M5.3).
- [x] Seçme kipi: açıkken tıklama sayfanın callback'ine gitmiyor, seçim
  host'a geliyor; kapanınca sayfa tıklamayı yine alıyor.
- [x] Halkalar: kare süreleri, log, olaylar, kaynak istekleri, kirlenme
  nedenleri. Gözlemci yokken ayırma yok (sayaçlı ayırıcı); halka dolunca
  en eskisi düşüyor.
- [x] `inspect_at` ve vurgunun M2'den kalan testleri aynı.

### M7.2: `erk-devtools` ve Elements

- [x] `crates/erk-devtools`: gömülü arayüz, bağlı pencere, sekmeler,
  `enable` ve tuş (karar 7). `erk-shell`'de F12.
- [x] Elements: sanallaştırılmış ağaç, öznitelikler, açma ve kapama,
  seçme kipi, seçili düğümün sayfada vurgusu. Seçim iki yönlü: ağaçta seçmek
  sayfada vurgular, sayfada seçmek ağaçta o satıra gider.
- [x] Silinen düğüm DevTools'u düşürmüyor: ağaç bir sonraki karede
  güncelleniyor, seçili düğüm silindiyse seçim boşalıyor (`STALE_NODE`
  bir hata değil, bir durum).
- [x] **Muhafızlar:** `erk-devtools` projeden yalnızca `erk`'e bağımlı
  (karar 1); `check-no-listening.sh` (karar 10). Proje kurallarına
  satırlarıyla.
- [x] Altın görüntüler: Elements, `examples/m2-demo.html` üstünde.

### M7.3: Styles, Computed, Layout

- [x] Styles: kurallar önceliğe göre, kaynağıyla; geçersiz kılınan
  bildirimin üstü çizili; `:hover` ve öteki durumların zorlanması;
  bildirimi düzenlemek, eklemek, kapatmak (karar 4). Açık soru 3'ün
  cevabı.
- [x] Computed: hesaplanmış stil, Erk'in kullandığı longhand'ler
  (p1-contract §8.1); değeri veren kurala gitmek.
- [x] Layout: kutu modeli (kenar boşluğu, kenarlık, dolgu, içerik)
  `node_box`'tan, sayfada vurguyla aynı renkler.
- [x] Test: Styles'ta bir değeri değiştirmek sayfanın karesini değiştiriyor
  ve yalnızca etkilenen elemanlar yeniden stilleniyor (kirlenme
  günlüğüyle).

### M7.4: Events, Performance, Console, Resources, Accessibility

- [x] Events: host'a giden olaylar (tür, hedef, zaman); hedefe tıklamak
  Elements'te seçiyor.
- [x] Performance: kare başına aşama süreleri, zaman çizelgesi, bir karenin
  kirlenme nedenleri ("Düğüm 742 neden yeniden yerleşti?",
  p2-incremental).
- [x] Console: host'un logları ve Erk'in uyarıları, düzeye göre süzme.
  JavaScript konsolu değildir (yol haritası).
- [x] Resources: Erk'in host'tan istediği kaynaklar, türleri, durumları,
  boyutları. Ağ paneli değildir.
- [x] Accessibility: seçili düğümün rolü, adı, değeri ve durumu,
  erişilebilirlik ağacında yeri (M5.11).

### M7.5 öncesi: Bağlı stil sayfaları

- [x] `<link rel=stylesheet href>` host'un kaynak callback'inden yükleniyor
  (p1-contract §6), sayfalar belge sırasında kaskada giriyor; eşleşen
  kurallarda kaynağı bağlı sayfa (`href`, satır, sütun). Test: `<style>`
  ile sırası karışık bağlı sayfalar Chrome'la aynı sırada; yüklenemeyen
  sayfa log'a gidiyor, sayfanın geri kalanı çiziliyor.

### M7.5: Hot reload

- [x] p1-contract §6: `resource_changed(url)`. Stil sayfası artımlı yeniden
  stilleniyor, görüntü yeniden çözülüyor.
- [x] Test: bir alana yazılmış metin, odak ve seçim, bir CSS kaynağı
  değişince duruyor; değişen sayfanın kuralları uygulanıyor; başka sayfanın
  eşleşebileceği elemanlar yeniden stillenmiyor.
- [x] Dosya izleme yardımcısı (`erk-devtools`, yoklama) ve
  `erk-shell --watch`: CSS durum korunarak, HTML belge yeniden yüklenerek
  (yürütme notları, M7.5 (dosya izleme)).

### M7.6: C-ABI ve bağlamalar

- [x] `erk_devtools_enable`, `erk_devtools_toggle` ve `erk_resource_changed`
  (ABI 22). Her bağlamada düşük seviyede ve nesne katmanında; `hello.c`
  F12'yi etkinleştiriyor.
- [x] Açık soru 1'in cevabı: kütüphanenin DevTools'la ve DevTools'suz
  boyutu, B1–B11 aynı oturumda.
- [x] README'ler: DevTools'un nasıl açıldığı, her dilde.

### M7.7: Kabul

- [x] B22 ve B23 (aşağıda) yayımlı.
- [x] Bellek: DevTools kapalıyken ve açıkken, M6.6'nın yöntemiyle
  (`tests/hosts/memory.ps1`).
- [x] Elle kabul, işletim sisteminin girdisiyle (M6.6'nın yöntemi):
  - gerçek F12 DevTools'u açıyor;
  - seçme kipinde sayfaya gerçek bir tıklama öğeyi seçiyor;
  - Styles'ta bir değer değişince sayfa değişiyor;
  - Layout ve Performance doluyor.

  Her dilde README örneğiyle (`tests/hosts/devtools.ps1`).
- [x] README ve `roadmap.md`'de M7 "Bitti".

### Ölçüm: B22 ve B23

- **B22:** DevTools açıkken sayfanın maliyeti. `erk-10000.html`'de B15'in
  kaydırması, DevTools kapalı ve Elements açıkken, aynı oturumda.
  Önerilen ölçüt: açıkken p95 kapalıyken olandan en çok 1 ms fazla.
- **B23:** DevTools'un kendi hızı, B1'in 10 bin düğümlü sayfasında.
  Elements'i açmak, sayfada seçilen bir düğüme ağaçta gitmek ve ağacı
  kaydırmak. Önerilen ölçüt: açmak p95 ≤ 100 ms, gitmek ve kaydırmanın bir
  karesi p95 ≤ 16,7 ms.

Ölçütler ilk ölçümden sonra kesinleşir. Tutmazsa sebep ve karar yürütme
notlarına yazılır (M5'in yöntemi).

### M7 kabulü

- [x] F12 ile açılan DevTools, kendi uygulamasında sayfadan bir öğe
  seçiyor (test; pencereyle elle).
- [x] Seçilen öğenin stilini değiştiriyor ve sayfa değişiyor (test;
  pencereyle elle).
- [x] Kutu modelini ve karenin aşama sürelerini gösteriyor (altın
  görüntü).
- [x] DevTools'un kendisi Erk ile çiziliyor, yalnızca `erk`'in herkese açık
  API'siyle (muhafız).
- [x] Motor hiçbir portu dinlemiyor (muhafız).
- [x] CSS hot reload sayfanın durumunu koruyor (test): diskteki dosyadan
  kareye `erk-shell`'in `a_changed_sheet_shows_and_the_page_keeps_its_state`
  testi (yazılan değer ve odak), motorda `crates/erk/tests/reload.rs`'in
  `typed_text_focus_and_selection_survive_a_sheet_change` testi (seçim de).

---

## Yürütme Notları

### Plan

| Konu | Not |
|---|---|
| İnceleme raporları | Planın yazıldığı gün `docs/reviews/`'ta izlenmeyen rapor yoktu |
| Yol haritasından sapmalar | Yol haritası "önce süreç içi, ikinci pencere olarak" diyor ama bugün Erk süreç başına tek pencere açabiliyor (winit'in tek döngüsü, karar 2). İkinci pencere bu yüzden taşın ilk adımı (M7.0). Hot reload'da izleme host'un, Erk'in payı `resource_changed` (karar 5); yol haritasının satırı bu ayrımı söylemiyordu |
| p1-contract §1.2 | "Birden fazla pencere birden fazla `ErkApp` ile" cümlesi uygulamada hiç tutmadı: her `App` kendi `EventLoop`'unu kuruyor, winit ikincisini reddediyor. M6'nın pencere testleri bu yüzden her senaryoyu ayrı bir süreçte koşuyor. Cümle M7.0'da bağlı pencereyle düzeltilir |

### M7.0

| Konu | Not |
|---|---|
| İnceleme raporları | Başlarken `docs/reviews/`'ta izlenmeyen rapor yoktu |
| API | `App::attach(app) -> Attachment`, `attached`, `attached_mut`, `detach`, `input_attached`; `Context::on_with_owner(node, kind, \|cx, owner, event\|)`. Callback türü iki kollu bir enum oldu (`Own`, `WithOwner`); dağıtım sahibin bağlamını `Option<&mut Context>` olarak taşıyor. Bağlı uygulamalar sahibin `App`'inde bir `Vec`'te; döngü sahibin `cx`'ine ve bağlı uygulamaya ayrık alanlardan ayrı `&mut` veriyor, `unsafe` ve `Rc<RefCell>` yok (karar 2'nin şartı) |
| Planda olmayan kararlar | (1) Bağlı pencere kapanınca uygulama bırakılıyor, bağlı kalmıyor: kapalı bir pencereyi tutan "ölü" bağlama için ayrı bir durum ve sorgu gerekirdi; Chrome'un DevTools'u da kapanınca gider, F12 yeniden kurar. Sahibin penceresi kapanınca bağlılar da bırakılıyor. (2) Bağlama tek düzey ve aynı tür (iki pencereli ya da iki ekransız): iç içe bağlama döngünün dolaşmasını ağaca çevirirdi, karışık tür ise ekransız uygulamanın karesini pencereli sahibin turunda bekletirdi. (3) `on_with_owner` aboneliği, girdi sahibin üzerinden gelmediyse çağrılmıyor, diğer abonelikler çağrılıyor; bağlı uygulamaya `attached_mut(id).input(...)` ile doğrudan verilen girdinin sahibi yok. Ekransızda sahibin üzerinden giden yol `input_attached` |
| winit | Bağlı pencereler sahibin döngüsünde `resumed`'da, pompalanan pencereye turlar arasında bağlananlar bir sonraki turun `new_events`'inde açılıyor. Raster'ın kullanıcı olayları (`Painted`) hangi pencereden geldiğini taşıyor; erişilebilirlik olayları zaten pencere kimliğini taşıyor. Panik hangi pencereden gelirse gelsin döngünün tek yerine (`Host::panic`) gidiyor ve `run`/`pump`'tan çıkıyor |
| Windows'ta gerçek tıklama | M6.0'ın pencere testi Windows'ta tıklamıyordu. Plan iki platformda gerçek tıklama istiyor: test artık Windows'ta PowerShell'den `FindWindow`, `SetWindowPos`, `ClientToScreen`, `SetCursorPos` (imlecin yeri denetleniyor) ve `mouse_event` ile tıklıyor (M6.6'nın elle kabulündeki yöntem; `SendInput` orada 0 dönmüştü). Pencereleri taşıma ve tıklama başka bir iş parçacığında, test pencereleri pompalarken: `SetWindowPos` pencerenin iş parçacığını bekler. Linux'ta Xvfb'nin pencere yöneticisi yok, iki pencere üst üste açılıyor; xdotool `windowmove` ile ayrılıyor |
| Kullanıcının kapatması | Windows'ta bağlı pencereye `WM_CLOSE` gönderiliyor (kapatma düğmesinin gönderdiği), Linux'ta Xvfb'de soracak pencere yöneticisi yok: orada host kapatıyor. `run` senaryosunda iki platformda da host kapatıyor |
| Testler | Ekransız (`crates/erk/tests/attach.rs`, 9 test): sahibin `tick`'i bağlıyı boyuyor; girdi yalnızca verildiği belgeye gidiyor; `on_with_owner` sahibin bağlamını alıyor, sahip yokken çağrılmıyor; sahibin id'leri bağlıda eski; tür ve düzey sınırları; `detach`; bağlı uygulamanın kendi `run`/`pump`'ı reddediliyor; `next_tick` bağlıyı sayıyor. Pencere (`crates/erk/tests/window.rs`, her senaryo kendi sürecinde): pompalanan sahip iki pencereyi açıp ilk karelerini çiziyor, her pencereye gerçek tıklama kendi belgesine gidiyor (bağlının callback'i sahibin sayfasına yazıyor), bağlı pencere kapanınca uygulama gidiyor ve sahip sürüyor, turlar arasında bağlanan bir sonraki turda açılıyor, sahip kapanınca hepsi gidiyor; `run` iki bağlıyı sürüyor, biri kapanınca öteki çalışmaya devam ediyor, sahip kapanınca `run` dönüyor; bağlının callback'indeki panik pompadan çıkıyor |
| Mutasyonlar | Ekransız testlerde 10 mutasyonun 10'u yakalandı: `tick`'in bağlıları atlaması; `input_attached`'ın sahibi vermemesi; `WithOwner` callback'inin hiç çağrılmaması; türlerin karşılaştırılmaması; bağlının bağlı alabilmesi; bağlıları olanın bağlanabilmesi; bağlının kendi döngüsünü kurabilmesi; `attach`'in uygulamayı işaretlememesi; `detach`'in işareti bırakmaması; `next_tick`'in bağlıyı saymaması. Pencere testinde 8 mutasyonun 8'i (Windows'ta): bütün olayların sahibe gitmesi; host'un ve kullanıcının bağlıyı kapatmasının yok sayılması; turlar arasında bağlananın açılmaması; `run`'ın ve `pump`'ın bağlıları tutması; bağlının karelerinin sahibinki sayılması; bağlının callback'ine sahibin verilmemesi |
| X'te pencerenin gidişi | İlk CI çalışmasında Linux'ta "bağlı pencere gitti" denetimi düştü: winit X11'de bırakılan pencerenin yok edilme isteğini sunucuya hemen göndermiyor, istek döngünün bir sonraki turunda gidiyor. Bağlı uygulama ve penceresi bırakılmıştı (handle'ı artık hiçbir şeye ulaşmıyordu), yalnızca X sunucusu henüz duymamıştı. Test artık pencerenin ekrandan gidişini döngü dönerken, zaman sınırıyla bekliyor: pompalamada turları sürerek, `run`'da öteki uygulamaya iş göndererek. İkinci CI çalışması `run` döndükten sonra beklemenin de yetmediğini gösterdi: winit X bağlantısını süreç boyunca statik tutuyor, kapanmıyor; son turdan sonra kalan istekleri hiçbir döngü göndermiyor. Bu sahibin kendi penceresi için de böyle ve motor bunu `unsafe` ya da X bağımlılığı olmadan değiştiremez; `run`'dan sonraki ekran denetimi kaldırıldı. Son turundan sonra duran host'un pencereleri, bir sonraki X isteğine ya da süreç bitene kadar ekranda kalır |
| Windows'ta takılma | Üçüncü CI çalışmasının yeniden denemesinde Rust pencere testi Windows'ta (yazılım sürücüsü, WARP) 60 saniye bekleyip kesildi; normalde birkaç saniye sürüyor. Go bağlamasının `run` senaryoları da aynı makinede ara sıra takılıyor, bu M7.0'dan önce de görüldü (19 Aralık, `m6/node-packages`). Kök henüz bilinmiyor, ayrı bir işte inceleniyor. Testin bekçisi tek bir toplam süreydi ve nerede takıldığını söylemiyordu; artık her adımı ayrı sayıyor ve takılan senaryoyu adıyla yazıyor (pencere açmadan, iki yolda kasıtlı takılmayla denendi) |
| B1–B11 | Aynı oturumda, main'in (`249f0a5`) ve bu dalın yayın ikilileri sırayla, beşer tur (`examples/bench.rs`). Beş turun medyanı, main → M7.0: B1 24,13 → 23,24 ms; B2 29,25 → 30,27; B3 6,82 → 6,32; B4 7,64 → 6,44; B5 23,24 → 29,97; B6 13,86 → 14,24; B7 14,51 → 11,88; B8 50,91 → 50,36; B10 38,10 → 33,59. Makine gürültülü: aynı ikilinin tur medyanları kendi içinde %50–100 oynuyor (B2'de main 21,8–43,9) (B1'de main 21,3–33,4, M7.0 17,8–28,1; B5'te main 19,0–29,0, M7.0 20,2–34,4), farklar bu aralığın içinde ve tek yöne gitmiyor. Ekransız yolda değişen yalnızca boş bir `Vec`'in dolaşılması ve dağıtımda bir `Option` ile enum eşleşmesi; ölçülebilir bir fark beklenmiyordu |
| Döngü ölçümü (M6.4) | `bindings/node/bench/run.mjs` (20 sn boşta, 60 gerçek tıklama), M6.6'nın sahnelenmiş Node bağlaması iki `erk_ffi.dll`'le, sırayla ikişer kez. Boştaki CPU: main %7,49 ve %1,01, M7.0 %0,70 ve %1,24 (main'in ilk %7,49'u açılışın işi; M6.4'ün notunda da boştaki CPU medyanla okunuyor). Tıklamadan callback'e, tam 60 tıklamalı koşular: main p50 8,48 p95 14,71 ms, M7.0 p50 7,90 p95 15,25 ms. Öteki iki koşuyu betik "imleç pencerenin üstünde değil" diye kesti (ekranda fare oynadı): M7.0'ın 22 tıklaması p50 4,25 p95 13,59 (biri kaçtı, kesildiği anda), main'inki ölçülmedi. `setTimeout(10)`'un gecikmesi dört koşuda da p50 5,8–5,9 ms. Ölçütler (boşta %1'in altı medyanda, p95 ≤ 16,7 ms) iki tarafta da aynı yerde |
| Boyut | `erk_ffi.dll` main 25 283 584, M7.0 25 321 472 bayt (+37 888, %0,15); bütçe 27 805 747 |
| Sınanmayan yol | Ekran okuyucunun bağlı penceredeki eylemi (`AccessSync::act`) sahibin bağlamını taşıyor ama bir testte sürülmüyor. `act`'in kendisi birim testinde; M5.11'de de pencere tarafı (bağdaştırıcı, olaylar) gerçek bir ekran okuyucuyla elle denendi, CI platformun erişilebilirlik API'sini sürmüyor |
| Windows'ta takılmanın kökü | #178'de bulundu: Windows'ta winit `about_to_wait`'ten sonra çıkış bayrağına bakmadan bekliyor; Erk orada `exit()`'ten hemen sonra `ControlFlow::Wait` kuruyordu, döngü bir ileti daha bekledi. Takılan Go senaryoları ve bu testin 60 saniyelik kesilmesi aynı yoldan |
| Sonraki adımlara | Karar 7'nin F12'si döngünün içinde, sayfadan önce bir uygulama bağlamak istiyor. Döngü sahibin `&mut App`'ini tuttuğu için bu bir döngü kancasıyla (M7.4/M7.6) yapılabilir; bugünkü yapı engel değil |

### M7.1

| Konu | Not |
|---|---|
| İnceleme raporları | Başlarken `docs/reviews/`'ta izlenmeyen rapor yoktu |
| Bağlı stil sayfaları | Plan eşleşen kuralların testinde bağlı sayfa istiyordu, ama Erk `<link rel=stylesheet>`'i hiç yüklemiyor: yükleme host'un kaynak callback'inden, belge sırasında kaskada giriş ve yüklenemeyen sayfanın davranışı başlı başına bir iş. M7.5'ten önce kendi adımı oldu (yukarıda); hot reload zaten bir stil sayfası kaynağının değişmesini istiyor. M7.1'de kaynak türü (`RuleOrigin`) onlara yer bırakıyor |
| Kural ağacından kurala | Stylo 0.20'de kural ağacının düğümü yalnızca bildirim bloğunu ve kaskat düzeyini tutuyor, kuralın kendisini değil. Blok, sayfaların stil kuralları arasında işaretçi kimliğiyle yeniden bulunuyor (iç içe kurallar ebeveynin seçicileriyle, `@media`, `@supports`, `@container`, `@layer`, `@scope`, `@starting-style` içleri dahil); `style` özniteliğinin bloğu elemanın kendi bloğu. Bulunamayan blok düzeyine göre sunum ipucu ya da animasyon sayılıyor. Reddedilen: her kareyle kuralları da kaydetmek (her eleman için, kimse sormazken) |
| Geçersiz kılınma | Bildirim, daha güçlü bir düzeyde aynı fiziksel özelliği koyan bir bildirim varsa geçersiz; mantıksal özellikler elemanın yazma kipiyle fiziksele çevriliyor. İlk mutasyon turu bir bloğun içindeki sırayı korumayan değişikliği kaçırdı: mantıksal ve fiziksel bildirimi aynı kenara koyan bir kural için ayrı test eklendi |
| Çerçeve iş parçacığı | Yeniden stilleyici Stylo'nun stylist'i `Send` olmadığı için kare iş parçacığında yaşıyor. Sorgu sayfayı oraya bir kare gibi gönderiyor (`Task::Rules`), bu yüzden `Context::matched_rules` `&mut self` alıyor. Reddedilen: sayfayı o iş parçacığına referansla ödünç vermek (`unsafe` ister) |
| `cssparser` | Seçiciler cssparser'ın `ToCss`'iyle metne dönüyor; Stylo bunu yeniden dışa açmıyor. `erk-style` cssparser'a doğrudan, Stylo'nun kullandığı sürüme sabit (`=0.37.0`) bağlandı: kilitte yeni crate yok, iki kilide de yalnızca bir satır girdi |
| Chrome kâhini | `crates/erk/tests/rules/selectors.html` (27 kural, 18 eleman: birleştiriciler, yapısal sözde sınıflar, `:is`/`:where`/`:not`, öznitelik seçicileri, iki `@media`, iki `@supports`, seçici listesi). Yakalama (`capture_chrome_rules`, `--ignored`) sayfanın kopyasının `<head>`'ine bir betik koyuyor: gövdenin sonuna konan betik `:last-child`'ı bozuyordu. Çıktı `selectors.chrome.txt`, başlığında Chrome sürümü (159.0.8154.113) ve sayfanın özeti; değişen sayfa yeniden yakalanmadan testi kırıyor. İlk karşılaştırmada tek fark `@supports (display: grid)` idi: Erk'in Stylo'sunda grid tercihi kapalı (`layout.grid.enabled`, grid "Later"); sayfa `display: flex` sorusuna çevrildi |
| Zorlanmış durumlar | `Context::force_state(node, ForcedState, bool)` ve `forced_states(node)`. Durum `Interaction`'a eleman başına bir liste olarak giriyor ve stil, kullanıcının durumunu işaretlediği yerden (`marks`) işaretliyor: anlık görüntüyle artımlı yol (M5.3), yeni bir yol yok. Planın "işaretçi gerçekten üstündeyken olanla aynı" ölçütü elemanın kendisi için tutuyor; ataları Chrome'daki gibi zorlanmıyor (`div:hover > p` zorlanmış `p`'de eşleşmiyor). Reddedilen: kullanıcının durumu gibi ataya da yaymak; DevTools'ta seçilen eleman ile stilini görmek istenen eleman aynı, ve Chrome'la ayrışırdı |
| Zorlanmış durumların testleri | `crates/erk/tests/forced.rs` (8): gerçek işaretçi hover'ıyla aynı hesaplanmış stil ve belge değişmiyor; yalnızca seçicisi soran eleman stilleniyor (1, soran olmayan 0, ikinci kez zorlamak 0); beş durumun her biri yalnızca kendi kuralını açıyor; birlikte zorlanan durumlar ve elemanlar; atalara yayılmıyor; kullanıcının durumuyla toplanıyor; metin düğümü ve eski id, yeni belge; silinen eleman. `erk-style`'da: zorlanmış durum kare kare tam stile eşit ve yalnızca stillediği yuvaları okuyor (1 stillenen, 4 okunan; 200 paragraflık sayfa) |
| Zorlanmış durumların mutasyonları | 11 mutasyonun 11'i yakalandı: zorlanan durumların işaretlenmemesi; `:hover`'ın `:active`, `:focus-visible`'ın ve `:focus-within`'in `:focus` diye zorlanması; atalara yayılması; zorlamanın kare istememesi; stilin zorlananları görmemesi; metnin eleman sayılması; durumların zorlandığı sırayla verilmesi; bırakmanın yok sayılması; zorlamanın ağacın tamamını dolaşması. Sonuncusu `erk` testlerinden kaçtı (stillenen yine 1); 609 yuva okuyordu, okunan yuvaları sayan `erk-style` testi bunun için eklendi |
| Seçme kipi | `Context::pick(\|cx, node\|)`, `cancel_pick`, `picking`. Seçimi host'a bildirmenin yolu tek seferlik bir callback: kip bir seçimle bittiği için (Chrome'un denetleme kipi de öyle) callback'in ömrü kipinkiyle aynı, ve DevTools (M7.2) onu `AppHandle` ile kendi uygulamasına taşıyabilir. Reddedilen: host'un yokladığı bir `take_picked` (host döngüsü olmayan bağlamalarda bekleyen bir sorgu ister) ve kipin host kapatana kadar açık kalması (her seçimden sonra host'un kapatmayı unutması sayfayı tıklamasız bırakır). İşaretçi motora tek yoldan gidiyor (`App::input_from`); kip onu orada alıyor, motorun hover'ı ve basılı düğümü değişmiyor. Seçen basışın bırakılışı kip bittikten sonra geliyor: yarım bir tıklama olarak sayfaya gitmesin diye o da yutuluyor |
| Seçme kipinin testleri | `crates/erk/tests/pick.rs` (8): basış altındaki düğümü seçiyor, sayfaya tıklama da odak da gitmiyor, kip bitiyor ve sayfa tıklamaları yine alıyor; hareket vurguluyor (aynı vurgunun karesiyle piksel piksel), `:hover` olmuyor, çıkış vurguyu kaldırıyor; ikincil ve orta düğme seçmiyor ve sayfaya gitmiyor, görüntü alanı dışında seçecek bir şey yok; kipten önce başlayan basışın ve seçen basışın bırakılışı sayfaya gitmiyor; iptal vurgusuz bitiriyor; yeniden seçmek callback'i değiştiriyor; callback yeniden seçebiliyor; seçilen vurgulu kalıyor, yeni belge kipi bitiriyor. `inspect.rs`'teki M2 testleri değişmedi |
| Seçme kipinin mutasyonları | 13 mutasyonun 13'ü yakalandı: işaretçinin sayfaya gitmesi; hareketin vurgulamaması; çıkışın vurguyu bırakmaması; her düğmenin seçmesi; seçimin kipi bitirmemesi; seçen basışın ve kip açıkken bir bırakılışın sayfaya gitmesi; yeni belgenin kipi tutması; iptalin vurguyu ve kipi bırakmaması; seçilenin vurgulanmaması; boşluğa basışın kipi bitirmesi; yeniden seçmenin ilk callback'i tutması |
| Halkalar | `Context::observe(Capacities)`, `stop_observing`, `records() -> Option<&Records>`; `Records`'ta beş `Ring` (en eskisi önce, `capacity`, `dropped`). Halkalar `Context`'te, çünkü DevTools'un callback'leri `&mut Context` alıyor; kare süreleri, log ve kaynak istekleri `App`'ten oraya yazılıyor. Host'un kendi log satırı için `App::log` herkese açık oldu: Console host'un loglarını da gösterecek (karar 3). Log halkası host'un log düzeyine bakmıyor: düzeyin altındaki satırı host'un callback'i görmüyor, Console görüyor |
| Kirlenme nedenleri | `erk-invalidation`'ın `Causes` tamponu (p2-incremental §3.3) bugüne kadar hiçbir yerde kaydedilmiyordu ve kapısı bir derleme özelliğiydi (`inspect`). M7'nin şartı çalışma anında bir gözlemci: sayfa gözlemlenirken bir `CauseLog` tutuyor (`erk-renderer/src/dirt.rs`), her karede günlüğün birleştirdiği değişiklikleri, stili değişen elemanları ve layout'u değişen her tohumdan yukarı, ataları `ChildLayout(çocuk)` ile kaydediyor; bir ata karede bir kez, ilk ulaşan tohumla. `erk` her karenin hazırlığından sonra kayıtları alıp host'un düğümlerine çeviriyor; o ana kadar giden düğümün kaydı tutulmuyor. Sözlük p2'ninkinden genişledi: `Children`, `Value`, `Style`, `TopLayer`; `ParentLayout` bu adımda kaydedilmiyor: zincir için yukarı yön (çocuktan ataya) yetiyor, aşağı yönün (ebeveynden çocuğa) kaydı layout'un içine girmeyi ister ve DevTools'un bir paneli onu istediğinde gelir; kaynağın gelişi köke yazılıyor. Reddedilen: `inspect` özelliğini açmak; yayın derlemesinde DevTools'u imkânsız kılardı, ya da her derlemede ayırma getirirdi |
| Halkaların testleri | `crates/erk/tests/records.rs` (9): gözlemci yokken kayıt yok, gözlemle boş halkalar; kare halkası son kareleri tutuyor, düşenleri sayıyor, boyamayan tur kaydetmiyor; log halkası host'un düzeyin altındaki satırını ve Erk'in uyarısını (reddedilen görüntü) tutuyor, host'un callback'i yalnızca kendi düzeyini görüyor; olaylar ve engellenmeleri; kaynaklar yüklenen, eksik ve bekleyen, sonra cevaplanan; nedenler metinden köke zincir; ata karede bir kez; sınıf, satır içi stil, öznitelik, çocuk, görüntü alanı; yeniden gözlem boş başlıyor, gözlemsiz karelerin izi kalmıyor, yeni belge gözlemleniyor. `records_alloc.rs`: dhat'in saydığı ayırmalarla aynı adımlar (metin değişikliği, tıklama, log satırı, kare) gözlemden önce ve sonra adım başına aynı sayıda, gözlemlerken daha çok ayırıyor (sayım kayıtları görebiliyor). `erk` `unsafe`'i yasakladığı için sayaçlı ayırıcı yerine dhat (M5.13'ün ölçümündeki dev-dependency) |
| Halkaların mutasyonları | 21 mutasyonun 21'i yakalandı: durdurmanın kayıtları tutması; sayfanın gözlemsiz neden kaydetmesi; dolu halkanın büyümesi ya da en yeniyi düşürmesi; düşenlerin sayılmaması; log halkasının log düzeyine uyması; engellemenin, eksik cevabın, sürenin, karelerin, isteklerin, olayların kaydedilmemesi; nedenlerin hiç alınmaması; yeni belgenin gözlemlenmemesi; yukarı yürünmemesi; atanın iki kez açıklanması; sınıfın ve satır içi stilin öznitelik sayılması; stil, çocuk ve görüntü alanı nedenlerinin kaydedilmemesi |
| Mutasyonlar | 13 mutasyonun 13'ü yakalandı: önem düzeyinin yok sayılması; mantıksal özelliğin fiziksele çevrilmemesi; bloğun içinde öncekinin kazanması; `style` özniteliğinin ayırt edilmemesi; en az özgül seçicinin alınması; özgüllüğün yanlış açılması; satırın 0'dan sayılması; `@media` ve `@supports` içlerinin aranmaması; önemli düzeylerin ayrıca listelenmesi; sayfaların yanlış `<style>`'a bağlanması; yazar sayfasının UA sayılması; sahiplerin yeniden okunmaması |

### M7.2

| Konu | Not |
|---|---|
| İnceleme raporları | Başlarken `docs/reviews/`'ta izlenmeyen rapor yoktu |
| Sözleşme | Önce p1-contract (ayrı commit): §1.2 turda bağlanan uygulama o turun sonunda açılır; §7 döngü kancaları (`intercept_input`, `on_turn`; yalnızca Rust API'si) ve işlev tuşları; §8.1 `children`, `has_window`, "DevTools bir host'tur", "Silinen düğüm bir durumdur"; §11 iki yeni muhafızın satırı |
| Döngü kancaları | `App::intercept_input(\|app, input\| -> bool)`: uygulamanın her girdisi (pencereden, `input`'tan, sahibin `input_attached`'ından) sayfadan ve M7.1'in seçme kipinden önce kancalardan geçer; `true` dönen alır, sayfa da sonraki kanca da görmez. Bağlı uygulamanın girdisi kendi kancalarından geçer, sahibininkinden değil. `App::on_turn(\|app\|)`: uygulamanın kendi turundan (karesi hazır) sonra, bağlı uygulamaların turundan önce. Kanca çalıştıysa uygulama turunu bir kez daha alır, böylece kancanın değiştirdiği aynı turda görünür (değişiklik yoksa ikinci tur kare hazırlamaz). Gerekçe: F12'nin sayfadan önce yakalanması ve oradan bir uygulama bağlamak `&mut App` istiyor; DevTools'un penceresi sayfayı aynı turda, bu turun kirlenme nedenleriyle izlemeli. Reddedilen: bağlı uygulamaya iki bağlamlı bir tur kancası (kullanıcının kapattığı pencere bağlanmayı bitirince temizlik sahibin turunda yapılmalı, bağlı uygulama artık yok); host'un `tick`'ten sonra kendisinin çağırması (`run`'da host'un döngüsü yok) |
| `Key::Function(n)` | F1–F24 (winit'in `NamedKey`'inden). C-ABI M7.6'ya (ABI 22) kadar bunları `ERK_KEY_OTHER` olarak verir: ABI bu adımda değişmiyor |
| `children(node)` | `child_at` her çağrıda ilk çocuktan sayıyor; Elements'in satırları her yeniden kurulduğunda O(n²) olurdu (10 bin paragrafta 50 milyon adım). `Context::children` bir yürüyüşte veriyor. `has_window`: DevTools'un uygulaması sayfanınkiyle aynı türde olmalı (M7.0, tek düzey ve aynı tür) |
| Yorumun metni | `Context::text` bir yorum düğümünde boş dönüyordu; DOM'un `textContent`'i yorumun verisini verir. Düzeltildi (`inspect.rs`'teki testte); bir elemanın metnine yorum yine girmiyor |
| `erk-devtools` | `enable(&mut app, Options { key, config })` uygulamaya bir girdi kancası (tuş; basışı da bırakışı da yutar, sayfa tuşun hiçbir yarısını görmez) ve bir tur kancası bağlar; açılana kadar sayfayı ne gözlemler ne değiştirir. `DevTools::toggle/open/close/is_open/attachment/selected`. Arayüz HTML ve CSS'i crate'e gömülü (`include_str!`), ekransız sayfaya ekransız, pencereli sayfaya pencereli bir uygulama olarak bağlanıyor. Çerçeve (araç çubuğu: seçme düğmesi, sekmeler) `ui.rs`'te, paneller `panels/`'de bir `Panel` arayüzüyle (`title`, `mount`, `follow`, `show`, `reset`): M7.3 ve M7.4 panelini ekler, sekmesi kendiliğinden gelir. Sekmeye tıklamanın paneli değiştirmesi M7.3'ün ikinci paneliyle gelir: tek panelle değiştireceği bir şey yok, ilk yazılan dinleyiciyi hiçbir test tutamadı (mutasyonu yaşadı) ve silindi |
| Sayfayı izlemek | DevTools açıkken sayfayı gözlemler (host zaten gözlemliyorsa onun halkalarına dokunmaz, kapanınca yalnızca kendi başlattığını durdurur). Her turda nedenler halkasının toplamına (`dropped + len`) bakar; yeni nedenlerden biri ağacın gösterdiği bir şeyse (çocuk, metin, öznitelik, sınıf, satır içi stil) satırları yeniden kurar. Gözlem yoksa (host durdurduysa) her turda kurar |
| Yeni belge | Plan belge düğümünün değişmesini yeni belge saymayı düşünüyordu; ama `load_html` aynı arenayı kullanıyor ve belge düğümünün id'si aynı kalıyor (`a_new_documents_ids_replace_the_old_ones` bunu zaten söylüyor). Yeni belge artık "belge düğümünün önceki çocuklarının hepsi gitti" ile anlaşılıyor; o zaman açık elemanlar, kaydırma ve seçim sıfırlanıyor, `html` ve `body` yeniden açılıyor |
| Sanallaştırma | Satır modeli (düğüm, derinlik, tür) sayfadan, özyinelemesiz bir yürüyüşle kuruluyor; DevTools'un belgesinde yalnızca görünen satır kadar eleman var (görünen yükseklik / 18 px, yukarı yuvarlanmış, bir fazlası). Kaydırma Erk'te okunabilir bir kaydırma konumu olmadığı için DevTools'un kendi değeri: ağacın üstündeki tekerlek girdi kancasıyla alınıyor, satırlar kutusu `top` ile kaydırma artığı kadar yukarı itiliyor, kaydırma çubuğunun başparmağı ayrıca çiziliyor. Seçilen düğümün satırı görünmüyorsa görünümün ortasına getiriliyor (Chrome gibi). Satırın elemanı yalnızca gösterdiği satır değişince yeniden boyanıyor |
| Satırlar | Chrome'un Elements'i gibi: açılış etiketi öznitelikleriyle; kapalı eleman `<div …>…</div>`, boş eleman `<span></span>`, boş eleman türleri (`<br>`) kapanışsız, tek kısa metni olan eleman tek satırda (`<p id="one">One</p>`, 80 karaktere kadar); açık elemanın kapanış satırı; yalnızca boşluktan oluşan metin düğümü gösterilmiyor; yorum `<!-- … -->`, doctype `<!DOCTYPE html>`. Uzun değerler 200 karakterde `…` ile kesiliyor. İlk açılışta `html` ve `body` açık |
| Seçim iki yönlü | Satıra tıklamak düğümü seçer ve sayfada vurgular (`highlight`); üçgene tıklamak açar ya da kapatır. Seçme düğmesi sayfada M7.1'in seçme kipini başlatır (ikinci basış iptal eder, düğme kip boyunca yanar); sayfada seçilen düğümün ataları açılır, satırı seçilir ve görünüme gelir |
| Silinen düğüm | Hiçbir sorgu `unwrap` edilmiyor. Seçili düğüm silinince bir sonraki turda seçim boşalıyor, DevTools'un koyduğu vurgu kalkıyor, ağaç düğümsüz kuruluyor. Son kareden beri silinmiş bir düğümün satırına tıklamak hiçbir şeyi değiştirmiyor (vurgu `STALE_NODE` döner, önceki seçim ve vurgusu kalır, ağaç yeniden kurulur); seçme kipinde seçilip sayfanın turundan önce silinen düğüm de seçilmiyor. Silinen düğümün vurgusunu geri almak gerekmiyor: motor gitmiş bir düğüme kutu çizmiyor. İlk yazılan kod bunu ayrıca geri alıyordu ve silinmiş satıra tıklanınca seçimi boşaltıyordu; ikisi de mutasyonu yaşadı (hiçbir kareyi değiştirmiyordu), ikincisi önceki seçimin vurgusunu sayfada bırakıp seçimi boşalttığı için tutarsızdı. İkisi de silindi |
| Kapanış | Tuşla, `toggle`/`close` ile ya da DevTools'un kendi penceresinde tuşla: DevTools sayfada bıraktığını geri alıyor (vurgu, kendi başlattığı seçme kipi, kendi başlattığı gözlem) ve uygulamasını bırakıyor. Kullanıcı DevTools'un penceresini kapatırsa bağlanma M7.0'daki gibi bitiyor; geri alma sahibin bir sonraki turunda yapılıyor. DevTools'un kendi penceresindeki tuş kendisini doğrudan kapatamıyor (sahibin `App`'i orada yok): bir işaret koyuyor, sahibin tur kancası kapatıyor |
| `erk-shell` | Pencerede F12 DevTools'u açar; başlığı `DevTools — <sayfa penceresinin başlığı>`, sayfa penceresiyle aynı çizim yolu (GPU, GL). Ekran görüntüsü kipinde DevTools yok |
| Karar 8 (CSS) | DevTools'un CSS'i yalnızca `css-support.md`'nin "Supported" dediğini kullanıyor. Bir bulgu: satırlar ve sekmeler önce `line-height`'ı uzunlukla kullanıyordu; matris yalnızca `line-height: normal`'ı "Supported" sayıyor (uzunluk motorda çalışıyor, ama satırı ve testi yok). Yerine sabit yükseklik ve flex ile ortalama seçildi; matrise eklemek ayrı bir işin konusu. Yazı tipi `monospace`; ekransız testlerde ve altın görüntülerde gömülü Noto Sans'a düşüyor |
| Testler | `crates/erk/tests/hooks.rs` (12): kanca girdiyi sayfadan ve sonraki kancadan alıyor; işaretçiyi ve tekerleği seçme kipinden önce görüyor; kanca uygulama bağlayabiliyor, bu arada eklenen kancalar sonra geliyor; bağlı uygulamanın girdisi kendi kancalarından geçiyor; kancadaki panik girdinin girdiği yerden, tur kancasındaki turdan çıkıyor ve kancalar kalıyor; tur kancası kareden sonra çalışıyor ve bu turun değişikliğini görüyor; değiştirdiği aynı turda görünüyor (karesi ikinci bir uygulamanın aynı belgedeki karesine eşit); bağlı uygulamaların turundan önce çalışıyor; işlev tuşu sayfaya kendisi olarak gidiyor; `children` `child_at`'le aynı; `has_window`. `window.rs` birim testinde F1, F12, F24, F25. `erk-devtools`: `ui` birim testleri (2), `tests/devtools.rs` (10: tuş açıp kapatıyor ve sayfaya hiç gitmiyor; DevTools'un penceresindeki tuş kapatıyor; tuşsuz host açıyor ve F12 sayfanın; sayfayla aynı tür; DevTools'un olamayacağı bir yapılandırma hata ve sayfaya dokunmuyor; host gözlemlemiyorsa gözlemliyor ve kapanınca bırakıyor; kapanış seçimin vurgusunu, seçme kipini ve seçilen düğümün vurgusunu ayrı ayrı geri alıyor; seçme düğmesine ikinci basış kipi bitiriyor; penceresi kullanıcıca kapanan bir sonraki turda geri alıyor; çerçevede seçme düğmesi ve Elements sekmesi), `tests/elements.rs` (13: açılış satırları; üçgen açıp kapatıyor, satırın geri kalanı seçiyor; satır sayfada vurguluyor, karesi aynı vurgunun karesine piksel piksel eşit; sayfada seçilen düğüme gidiliyor; 10 bin paragrafta 23 satır elemanı, yarım satırlık tekerlek satırları yarım satır kaydırıyor, büyüğü kaydırıp sona dayanıyor, sona yakın seçim başa döndürüyor; ağacın dışındaki tekerlek kaydırmıyor; değişiklik bir sonraki karede; her değişiklik türü tek başına; silinen düğüm ağaçtan, seçimden ve vurgudan gidiyor; silinmiş düğümün satırı seçimi ve vurguyu değiştirmiyor; seçilip turdan önce silinen seçilmiyor; yeni belge ağacı sıfırlıyor; 500 düzey derin sayfada en derin düğüme gidiliyor), `tests/golden.rs` (3 altın görüntü: açılış, seçili `#count` ve vurgulu sayfa). `erk-shell`'de `devtools_options` birim testi |
| Derin sayfa | Plan "binlerce düzey" diyordu; ayrıştırıcı Blink gibi 512 düzeyde iç içeliği kesiyor (`MAX_PARENT_DEPTH`), 3000 `<div>`'lik bir sayfada en derindeki `<p>` metinsiz ve yüksekliksiz kalıyor, seçme kipi onun atasını seçiyor. Test 500 düzey kullanıyor. Satırları kuran yürüyüş yine özyinelemesiz: host `append` ile daha derin ağaç kurabilir |
| Altın görüntüler | `crates/erk-devtools/tests/golden/`: `elements-open.png` (m2-demo'da açılış), `elements-picked.png` (`#count` seçilmiş: atalar açık, satır ortada, kaydırma çubuğu), `elements-picked-page.png` (sayfa, vurguyla). Erk'in kendi çıktısı, `system_fonts: false` ile; CI'da üç platformda `cargo test --workspace` içinde bayt bayt karşılaştırılıyor (öbür altın görüntüler gibi) |
| Pencere testi | `window.rs`'e `--hooked`: çalışan bir pencerenin tur kancası ilk turda bir uygulama bağlıyor (F12'nin yaptığı gibi), `run` altında penceresi açılıyor ve iki pencere de çiziyor. Girdi enjekte etmiyor. Turda bağlanan uygulamanın penceresinin *aynı* turun sonunda açılması (`about_to_wait`'in turdan sonraki `open_attached`'ı) bir testte ayrı sınanmıyor: kaldırılınca pencere sahibin bir sonraki olayında açılıyor, ve sahibin kendi karesinin dönüşü o olayı her zaman getiriyor |
| Mutasyonlar (`erk`) | 14 mutasyonun 14'ü yakalandı: kancaların hiç sorulmaması; kancayı alan kancadan sonra da sorulması; bu arada eklenen kancaların kaybolması; panikten sonra girdi kancalarının ve tur kancalarının kaybolması; kancaların seçme kipinden sonra sorulması; tur kancasından sonra ikinci turun olmaması; tur kancasının kareden önce, bağlı uygulamaların turundan sonra çalışması; `has_window`'un tersi; `children`'ın ters sırası; işlev tuşlarının 0'dan ve yalnızca F12'ye kadar sayılması; yorum metninin boş dönmesi. İlk turda tur kancasının paniği yaşadı: o test yoktu, eklendi. Bir mutant yanlış yazılmıştı (kanca çağrısını taşımak yerine siliyordu), doğrusu koşuldu |
| Mutasyonlar (`erk-devtools`) | Son durumda 41 mutasyonun 41'i yakalandı. İlk tur 43'te 36: kaçan yedi mutantın dördü test boşluğuydu ve testi eklendi (kapanışın yalnızca seçimin vurgusunu geri alması: seçme kipinin iptali vurguyu da kaldırdığı için test onu ayrı sınamıyordu; seçme kipinde seçilen düğümün vurgusu; satırların kaydırma artığı kadar itilmesi: altın görüntüde kaydırma 0'dı; seçme düğmesine ikinci basış). Üçü hiçbir şeyi değiştirmeyen koddu ve kod silindi (yukarıda: silinen düğümün vurgusunu geri almak, silinmiş satıra tıklanınca seçimi boşaltmak, tek sekmenin tıklaması). Yakalananlar: tuşun bırakılışının sayfaya gitmesi, basışın ve bırakışın ikisinin de açıp kapatması, tur kancasının olmaması, kendi penceresinde tuşun bir şey yapmaması, pencereli sayfaya ekransız DevTools; kapanışta seçme kipinin, vurgunun, gözlemin kalması, host gözlemlerken gözlemin üstüne yazılması, kullanıcının kapattığı pencerenin hiçbir şeyi geri almaması; değişikliklerin, ayrı ayrı özniteliğin, sınıfın, satır içi stilin, metnin ve çocukların izlenmemesi, yeni belgenin görülmemesi; seçimde ataların açılmaması ve satırın görünüme gelmemesi, silinen seçimin kalması, `html` ve `body`'nin kapalı başlaması, bir satır elemanı eksik, kaydırmanın sınırlanmaması, üçgenin seçmesi ve satırın tamamının açıp kapatması, satırın vurgulamaması, tekerleğin her yerde ya da hiç kaydırmaması, kapanış satırlarının olmaması, tek metinli elemanın satıra sığmaması, yorumun kırpılması, satırın yalnızca ilk kez boyanması; altın görüntülerde seçili satırın, açık üçgenin, girintinin ve kaydırma çubuğunun yokluğu; seçme düğmesinin yanmaması |
| Muhafız: `check-devtools-deps.sh` | `cargo tree -p erk-devtools -e normal,build --target all --all-features --locked --depth 1`: projeden yalnızca `erk`. `check-invalidation-deps.sh`'ten farkı: adı `erk` ile başlamayan bir yol bağımlılığı da sayılıyor (cargo tree yolunu gösteriyor); `^erk` süzgeci onu kaçırırdı. Altı eşdeğer ihlalin altısı yakalandı: `erk-renderer`'a bağımlılık; `erk-dom`'a takma adla; derleme bağımlılığı; yalnızca macOS'ta `erk-style`; bir özelliğin arkasında `erk-renderer`; adı `probe` olan bir yol crate'i. Her ihlal önce kilidi güncelledi (`--offline`), böylece muhafızı `--locked` değil ihlalin kendisi düşürdü; geri alınınca geçti |
| Muhafız: `check-no-listening.sh` | Üç kısım. (1) Workspace crate'lerinin ve fuzz hedeflerinin git'in gördüğü bütün Rust dosyaları (src, testler, örnekler, derleme betikleri; yorumlar hariç): `net::` yolda, `std::{… net …}`, soket tipleri, libc ve rustix soket çağrıları, WinSock, adlandırılmış boru, `socket2`, `nix::sys::socket`. Plan yalnızca `src` diyordu; bir testin açtığı port da geliştiricinin makinesinde açık bir port. (2) Bağlamaların C, Go, Python ve JS/TS kaynakları: soket başlıkları ve çağrıları, Go'nun `net` paketleri, Python'un `socket`/`socketserver`/`http.server`'ı, Node'un `net`/`http`/`dgram`/`tls`'i, `createServer`, `Bun.serve`. (3) İki kilit dosyası, `check-no-js-engine.sh`'in yöntemiyle: sunucu, soket ve ağ istemcisi crate'leri. İstisnalar gerekçeli ve denetleniyor: kilitte `tokio` var (wasm-bindgen-futures, yalnızca WebAssembly) ama yalnızca `pin-project-lite`'a bağımlıyken geçiyor (`net` özelliği mio ve socket2'yi bağımlılığı yapar ve düşer); `zbus` ve `uds_windows` AccessKit'in Linux'ta AT-SPI için D-Bus istemcisi, port açmıyor; `async-io`, `polling`, `calloop` olay döngüsü. 27 kasıtlı ihlalin 27'si yakalandı: `std::net` yolu, satırlara bölünmüş `use` grubunda takma ad, glob import, `std::os::unix::net`, başka bir crate'in testi, izlenmeyen bir derleme betiği, fuzz hedefi, libc, rustix, WinSock, `CreateNamedPipeW`, Python `socket` ve `http.server`, Go `net` ve `net/http`, Node C'sinde `sys/socket.h`, `winsock2.h` ve `bind(`, JS `node:net`, `http` importu, `createServer`, `Bun.serve`, kilitte `mio`, `hyper-util`, `tokio-tungstenite`, `tokio`'nun `net` özelliği, fuzz kilidinde `tiny_http`; geri alınınca geçti. grep'in hatası "eşleşme yok" sayılmıyor (`xargs` grubunun 1'i cevap, 2'si hata) |
| Öteki muhafızlar | `check-binding-deps.sh`: `erk`'e bağımlı olabilenler `erk-devtools`, `erk-ffi`, `erk-shell` (karar 1: DevTools bir Rust host'u). CI'daki kabuk adımı: `erk-shell` projeden `erk` ve `erk-devtools`'a. İkisi proje kurallarının tablosunda güncellendi |
| Boyut | `erk-shell` ikilisi artık DevTools'u taşıyor (arayüz HTML/CSS'i ve Elements). Linux yayın ikilisinin bütçesi (`size` job'ı) yalnızca CI'da ölçülüyor; bu makinede Linux derlemesi yok. Aşarsa gerekçeyle yükseltilir |
| Açık kalan | Kapanınca DevTools'un uygulaması bırakılıyor; yeniden açmak belgesini yeniden kuruyor (ölçülmedi, m2-demo'da ekransız testte fark edilir bir gecikme yok). `enable` iki kez çağrılırsa aynı tuşa iki DevTools bağlanıyor (belgelendi). Seçili satırın klavyeyle gezilmesi (ok tuşları) yok: plan istemiyor, M7.3'te Styles'la birlikte değerlendirilir. M7 kabulündeki iki muhafız maddesi ("yalnızca `erk`'in herkese açık API'si", "hiçbir port") bu adımın muhafızlarıyla karşılanıyor; işaretlemesi M7.7'nin |

### M7.3

| Konu | Not |
|---|---|
| İnceleme raporları | Başlarken `docs/reviews/`'ta izlenmeyen rapor yoktu |
| Sözleşme | Önce p1-contract (ayrı commit): §8.1'e `Context::longhands(name)`, vurgunun dört bölgesi ve Chrome'un renkleri, Styles'ın düzenlemesinin yalnızca bildirimin aralığını değiştirdiği (canlı düzenleme) |
| `longhands(name)` | Styles yazılanı gösteriyor (shorthand'iyle, yazıldığı gibi), motorun eşleşen kuralı ise longhand'leri veriyor. Hangi longhand'in hangi yazılı bildirimden geldiğini bilmek için motorun eşlemesi gerekiyordu: shorthand'in longhand'leri, longhand'in kendisi, takma adın gerçek adı (`word-wrap` → `overflow-wrap`), özel özellik kendisi, bilinmeyen ad `INVALID_ARGUMENT`. Belgesiz, yalnızca Rust API'si (C-ABI M7.6'nın). Reddedilen: DevTools'ta elle yazılmış bir tablo (Stylo'nun bildiğinden sapar, motorun "gerçek bilgisi" olmaktan çıkar, karar 1) |
| Vurgu dört bölge | Plan "sayfada vurguyla aynı renkler" diyordu; vurgu tek renkti (border kutusu, Chrome'un içerik rengi). Layout'un renkleri sayfadakilerle aynı olsun diye vurgu Chrome'un dört bölgesine bölündü: kenar boşluğu, kenarlık, dolgu halkaları şerit şerit, içerik dikdörtgeni; satır içi elemanın parçaları içerik renginde. `DisplayItem::Highlight` rengini taşıyor, döşeme özeti rengi de karıştırıyor (`every_field_an_item_paints_with_is_in_its_digest`'e renk mutasyonu eklendi). Negatif kenar boşluğu halkada sıfır sayılıyor (Chrome da çizmiyor): halkanın üst ve alt şeritleri border kutusu kadar geniş kalıyor. Display list dökümünün satırı aynı (`highlight x y wxh`), her şerit bir satır; `the_highlight_is_drawn_over_the_page_and_not_into_it` buna göre güncellendi. Layout'un CSS'i opak renkleri sayfanın beyaz üstündeki karışımına eşit yazıyor (`rgba` matriste yok): test sayfadaki ve DevTools'taki pikselleri bölge bölge karşılaştırıyor |
| Açık soru 3 | Cevabı "Açık sorular"da: DevTools kendi küçük okuyucusuyla (`panels/source.rs`) bildirimin aralığını buluyor; yeniden serileştirme bir deneme testinde shorthand'leri 14 longhand'e açtı, yorumları, kapatılmış ve geçersiz bildirimleri kaybetti |
| Karar 4'ten sapma | Karar `style` özniteliğinin `set_style_property` ile değişeceğini söylüyordu. `set_style_property` bütün özniteliği yeniden serileştiriyor: yorum ve kapatılmış bildirim (`/* color: red; */`) kaybolur, kapatmak hiç yapılamaz. Öznitelik de `<style>` gibi metin olarak düzenleniyor (`set_attr`), yalnızca bildirimin aralığı değişiyor. Sözleşme buna göre yazıldı |
| Styles | Kurallar en güçlüden, Chrome gibi: `element.style` (öznitelik yoksa boş, bildirim eklenebilir), sayfanın kuralları (`<style>:SATIR`, birden çok `<style>` varsa `<style> N:SATIR`), sunum ipuçları, UA kuralları ("user agent stylesheet"). Kaynak adını tek bir `match` veriyor; `RuleOrigin`'in kopyalanmasına dayanmıyor, `m7/linked-stylesheets`'in `Linked` türü oraya bir kol olarak girer. Yazılı bildirim eşleşen bildirimlere `longhands` ile bağlanıyor (metin sondan okunuyor: aynı bloktaki sonraki bildirim longhand'i öncekinden alır, aynı önemde olanlar eşleşir): eleman bir değerini alıyorsa etkin, hiçbiri motora ulaşmadıysa geçersiz (üstü çizili ve işaretli; bilinmeyen ad da), yoksa ezilmiş (üstü çizili). Durum çubuğu `:active`, `:hover`, `:focus`, `:focus-visible`, `:focus-within`'i M7.1'in zorlamasıyla açıp kapatıyor; zorlananlar kapanışta geri alınıyor. Değere tıklamak düzenler (Enter yazar, Escape bırakır, boş değer bildirimi siler), kutucuk kapatır ve açar, kuralın kapanış satırı yeni bildirim ekler (yalnızca `ad: değer` biçimi yazılır). UA, sunum ve animasyon kuralları düzenlenmiyor |
| `matched_rules`'ta bir hata (M7.1) | Aynı `style` özniteliğini taşıyan iki kardeşten ikincisinin kurallarında öznitelik yoktu: Stylo özniteliği aynı şeyi söyleyen kardeşlerin stilini paylaşıyor (`have_same_style_attribute` blokları içerikle karşılaştırıyor), kademede kardeşin bloğu duruyor ve M7.1 özniteliği yalnızca işaretçi eşitliğiyle tanıyordu. Artık sayfaların kurallarına bakıldıktan sonra içerik eşitliği de özniteliğin kuralı sayılıyor (aynı şeyi söyleyen bir sayfa kuralı sayfanın kalıyor). Styles'ın mutasyonlarından biri (seçim değişince listenin başa dönmesi) bu yüzden yaşıyordu: ikinci düğümün satırları az olduğu için kaydırma sınırda sıfırlanıyordu. Test `crates/erk/tests/rules.rs`'te |
| Düzenleme alanı | Alan panelle birlikte bir kez kuruluyor ve ekran dışında duruyor, düzenlenen şeyin üstüne konuyor. İlk yazılan sürüm alanı tıklamada satırın içinde kuruyordu; Erk'te odak ancak stillenmiş bir elemana gidebildiği için (`focusable` hesaplanmış stile bakıyor) alan odak almıyordu, yazılanlar kayboluyordu |
| Computed | `computed_style`'ın longhand'leri, sırasıyla. Satıra tıklamak Styles'a geçip o değeri veren bildirimi (en güçlü, etkin) işaretliyor ve görünümün ortasına kaydırıyor. Mantıksal longhand fiziksel karşılığına eşleniyor (`margin-block-start` → `margin-top`, `inset-inline-start` → `left`): Erk'te yalnızca yatay ve soldan sağa yazım var (`css-support.md`) |
| Layout | `node_box`'tan kutu modeli: dört bölge iç içe, kenarlar sayıyla (0 için Chrome gibi `-`, en çok iki ondalık), içerikte `genişlik × yükseklik` (border kutusundan kenarlık ve dolgu düşülmüş). Seçim yoksa ya da düğümün kendi kutusu yoksa bir ileti |
| Sekmeler | Sekmeye tıklamak paneli değiştiriyor (M7.2'nin bıraktığı dinleyici); `a_tab_clicked_shows_its_panel` dinleyicinin silinmesini yakalıyor. Gizli panel sayfadan okumuyor (eşleşen kurallar kare iş parçacığına gidiyor, M7.1); gösterilince okuyor. Panellerin `follow`'u sayfada bir değişiklik olduğunu `Shared::page_changed`'den öğreniyor: Elements'in göstermediği bir yeniden stil (host'un zorladığı bir durum) de sayılıyor |
| Ortak liste | Styles ve Computed `panels/lines.rs`'in tek yükseklikli satır listesini kullanıyor: Elements'in ağacı gibi kaydırma DevTools'un kendi değeri, tekerlek girdi kancasından, satırlar kutusu `top` ile itiliyor, iki uçta duruyor. Bir bulgu: panel sekmesine tıklanana kadar gizli, ve satırlarını kendisini yerleştiren kareden önce gösteriyor; Computed'dan gelinen ilk hedef görünüm yüksekliği bilinmediği için (0) ortaya değil en üste konuyordu. Elements'in yaptığı gibi Styles'ın yüksekliği pencereden tahmin ediliyor (pencere, araç çubuğu ve durum çubuğu); ilk kareden sonra ölçülen kullanılıyor |
| Karar 8 (CSS) | İki bulgu daha. `text-decoration` matriste yok (çizilmiyor): üstü çizili bildirim `inline-block` gövdenin içinde mutlak konumlu 1 px'lik bir çizgiyle çiziliyor. `rgba` renkler matriste yok: Layout'un bölgeleri opak, sayfadaki karışımın beyaz üstündeki değeri. Düzenleme alanı `position: fixed` |
| Altın görüntüler | `styles-hover.png` (m2-demo'da `#decrement`, `:hover` zorlanmış: `#decrement:hover` en üstte, ezilen `background`'lar çizili), `computed.png` (`#count`), `layout.png` ve `layout-page.png` (`#decrement`'ın kutu modeli ve sayfada dört bölgeli vurgusu). `elements-open.png` ve `elements-picked.png` dört sekmeyle yeniden üretildi; `elements-picked-page.png` aynı kaldı (`#count`'un kenar boşluğu, kenarlığı ve dolgusu yok, vurgusu tek içerik dikdörtgeni) |
| Testler | `crates/erk/tests/rules.rs`: `longhands` eşleşen kuralın longhand'leriyle aynı, longhand, özel özellik, takma ad, bilinmeyen ad. `crates/erk/tests/inspect.rs`: vurgu her bölgeyi kendi renginde boyuyor, kutunun dışını boyamıyor, satır içi elemanın satırları içerik renginde. `crates/erk/tests/rules.rs`'te ayrıca aynı özniteliği taşıyan kardeşler. `crates/erk/tests/inspect.rs`'te negatif kenar boşluğu. `crates/erk-renderer/tests/input.rs`: vurgunun display list satırları. `erk-devtools`: `tests/styles.rs` (19: kurallar ve kaynakları; birden çok `<style>`; ezilmiş, geçersiz, bilinmeyen, shorthand, önemli bildirimler; motorun hiçbir şeyini almadığı öznitelik; planın testi; öznitelikte düzenleme yorumu koruyor ve alan `!important`'ı tutuyor; boş değer siliyor; Escape yazmıyor; kapatıp açmak metni geri getiriyor; ekleme ve konumu, bildirim olmayan yazılmıyor; öznitelik yokken `element.style`'a ekleme; UA kuralı düzenlenmiyor; durum çubuğu ve kapanışta geri alma; host'un değişikliği üç panelde; yeni seçim Styles'ı ve Computed'ı baştan gösteriyor; Computed'ın satırları ve kurala gitmek (ortaya; görünümdeyse kaydırmadan), mantıksal longhand dahil; tekerlek ve iki uç; Layout'un sayıları; Layout'un renkleri sayfanınkine eşit), `tests/devtools.rs`'e sekme testi, birim testleri (`source.rs` 8, `layout.rs` 1, `styles.rs` 1), `tests/golden.rs`'e 3 test |
| Planın testi | `a_value_edited_in_styles_changes_the_page_and_restyles_only_what_it_reaches`: 200 paragraflı sayfada `.hot`'un `background`'u Styles'ta `red`'den `blue`'ya; `<style>`'ın metni yalnızca o değerde değişiyor, sayfanın pikseli maviye dönüyor, yeni kirlenme nedenlerinde `Cause::Style` yalnızca `#hot`'ta ve karede 10'dan az eleman stilleniyor. İlk yazımda paragrafların kuralı aynı `<style>`'daydı ve 201 eleman stillendi: bir `<style>`'ın metni değişince Stylo o sayfanın bütün kurallarının eşleşebileceği elemanları yeniden stilliyor (M5.3'ün söylediği de bu). Test bunu söylüyor: kural kendi sayfasında |
| Mutasyonlar | 78 mutasyon, üç turda. İlk tur 73'ün 72'si geçerli (biri yanlış yazılmıştı, düzeltilip koşuldu): 62'si yakalandı, 10'u yaşadı. Yaşayanlar: kaynak sütununun UTF-16 sayımı (test emojide rastlantıyla tutuyordu, iki baytlık harfle güçlendirildi); hedefin ortaya kaydırılması, görünümdeyse kaydırılmaması, kaydırmanın iki uçta durması, Computed'ın ve Styles'ın yeni seçimde başa dönmesi (testleri eklendi; ilki gizli panelin yükseklik bulgusunu, sonuncusu `matched_rules` hatasını buldu, ikisi de düzeltildi); vurgunun negatif kenar boşluğu, satır içi elemanın ikinci satırı (eşik bir satırın yüksekliğinin altındaydı), sıfır boyutlu şeritler (display list testi yakalıyor, ilk turda o test koşulmamıştı). İkinci ve üçüncü turda hepsi ve yeni eklenen dört mutasyon (yükseklik tahmini, `matched_rules`'ın içerik eşitliği, sırası, dalı) yakalandı. Bir mutant, öznitelik yokken `element.style`'ın özniteliği okuması, yaşadı: motor reddedilen bir özniteliğe de boş bir kural veriyor, kod hiçbir şeyi değiştirmiyordu ve silindi. Yakalananlar arasında: kaynak adı ve birden çok `<style>`; `element.style`'ın eklenmesi; yazılanın sondan okunması, önem eşleşmesi, sahiplenme; geçersiz ve bilinmeyen; UA'nın ezilmesi; çizili sınıf ve çizgi (altın görüntü); kutucuk; alanın odağı, `!important`'ı, ekran dışına konması, konumu; Escape, boş değer, bildirim olmayan ekleme; zorlamanın kaydı ve kaldırılması, kapanışta geri alma; `page_changed`; seçimde düzenlemenin ve hedefin bırakılması; hedefin işaretlenmesi ve kaydırılması; fiziksel eşleme; UA kuralına ekleme ve düzenleme; `source.rs`'in dizgi, parantez, iç içe kural, `;`, ayırıcı, girinti, ad, önem, yorumdaki `;`, açma; listenin tekerlek sınırı ve `top`'u; Computed'ın atlaması ve sekme değişimi; Layout'un `page_changed`'i, içerik boyutu, iletisi, `-`; sekme dinleyicisi; tekerlek zinciri; `longhands`'in özel özelliği, shorthand'i, takma adı; vurgunun bölge rengi, halkası, içeriği, özetteki rengi. **Yaşayan ve bilerek tutulan tek mutant:** gizli Styles'ın sayfadan okumaması (`shared.active != TITLE`). Bir maliyet bekçisi: `matched_rules` belgeyi kare iş parçacığına götürüyor ve Elements açıkken her sayfa değişikliğinde bunu yapmak boşa; çıktısı okunan bir şeyi değiştirmiyor, genel API'de bir okumayı görmenin yolu yok. Computed ve Layout aynı koşulu taşıyor. Bunlardan önce dört parça kod, hiçbir testin göremeyeceği için yazılırken silindi (düzenlenen bildirimin adının yeniden denetlenmesi, alanın genişlik hesabı, düzenleme bitince alanın boşaltılması, yeni belgede zorlama listesinin temizlenmesi) |
| Reddedilen | Kuralı yeniden serileştirmek (açık soru 3); `style` özniteliğini `set_style_property` ile düzenlemek (yukarıda); alanı tıklamada kurmak (odak almıyor); vurgu rengini DevTools'ta seçmek (sayfanın vurgusu motorun, renkleri sözleşmede) |
| Bağlı sayfalar | #182 birleşince `RuleOrigin::Linked` `origin()`'e girdi (eşleşme bilerek joker kolsuz: yeni bir kaynak türü derlemeyi kırar). Başlık Chrome gibi dosyanın son parçası ve satır (`site.css?v=2:3`; sorgu kalır, `#` sonrası düşer). Kural gösteriliyor ama düzenlenmiyor: metni host'un, sayfada yok. Test `a_linked_sheet_names_its_file_and_is_not_edited`; 4 mutasyonun 4'ü yakalandı (düzenlenebilir olması, `#`'in kalması, yolun tamamı, satırın düşmesi) |
| Açık kalan | Kalıtılan kurallar ("Inherited from …") gösterilmiyor: plan istemiyor, `matched_rules` yalnızca elemanınkileri veriyor. Alandan odak çıkınca (blur) yazılmıyor, Chrome yazar; Enter ya da Escape gerekiyor. `display: none` elemanın kuralı yok (motor stil hesaplamıyor, ileti gösteriliyor). Satırlar klavyeyle gezilmiyor. Bağlı stil sayfalarının kuralı (`RuleOrigin::Linked`) o dal birleşince `origin`'e bir kol ve metin kaynağı olarak girer. Kural seçicisinin ve yeni kuralın düzenlenmesi yok (plan istemiyor) |

### M7.4

| Konu | Not |
|---|---|
| İnceleme raporları | Başlarken `docs/reviews/`'ta izlenmeyen rapor yoktu |
| Sözleşme | Önce p1-contract (ayrı commit), §8.1 "Kayıtlar (M7.1)" maddesinin altına: olay kaydı onu işleyen turun zamanını taşır (host'un `now_ns`'i; iki tur arasında gelen girdi sonraki turundur, o zamana kadar `None`); kare süreleri kareyi hazırlayan turun zamanını taşır (zaman çizelgesi); her neden kaydı onu gösteren karenin numarasını taşır. Kayıtlar yine yalnızca Rust API'sinde, C-ABI'de değil. Reddedilen: olaya son turun zamanını vermek (girdiden önceki bütün boş bekleme kadar eski olurdu) |
| Kare numarası | Kare artık boyandığında değil, raster'a gönderildiğinde numaralanıyor: bir turun aldığı nedenler o turun gönderdiği kareyle damgalanabilsin diye. Pencerede raster önceki kareyi boyarken sonraki hazırlanabiliyor; boyanma anında numaralamak, nedenleri onlardan hiçbir şey göstermeyen bir kareye bağlardı. Boyanmadan yerine başkası gelen karenin süresi yok, numarası atlanıyor. Aynı turun gönderilmeyen önceki turlarındaki nedenler turun gönderdiği kareye gidiyor. `FrameTimings` C-ABI'de değişmedi (`ErkFrameTimings` adlı alanlardan kuruluyor) |
| Ortak liste | Beş panel bir sanal listeyi paylaşıyor (`panels/list.rs`): Elements'teki gibi DevTools'un belgesinde yalnızca görünen satır kadar eleman var (görünen yükseklik / 18 px, yukarı yuvarlanmış, bir fazlası), kaydırma DevTools'un kendi değeri ve tekerlek girdi kancasıyla alınıyor. Günlükler (Events, Console) sonlarını izliyor; kullanıcı yukarı kaydırınca izlemeyi bırakıyor, sona dönünce yeniden başlıyor. Satır yalnızca gösterdiği değişince yeniden boyanıyor. Listenin yüksekliği DevTools'un karesinden okunuyor: ilk gösterildiği turdan bir tur sonra |
| Satır içi kutu | Bir satırın her parçası (zaman, tür, hedef…) bir `span`; satır içi `span`'in kutusu yok (`node_box` hata), testler onu tıklayamıyordu. Bütün parçalar `inline-block` (sabit 17 px yükseklik, `vertical-align: top`); yalnızca sabit sütunlar taşanı kesiyor |
| Düğüm bağlantıları | Bir düğümü adlandıran parça (`div#list.x`, `"metin…"`, `<!-- -->`) mavi ve tıklanabilir; tıklamak düğümü seçiyor, sayfada vurguluyor ve Elements'te ona gidiyor (ataları açık). Events, Chrome gibi kullanıcıyı Elements'e götürüyor; Performance kendi karesinde kalıyor: seçimin vurgusu yeni bir kare çiziyor ve "en yeni kare" izleniyorsa açıklanan karenin yerini alırdı, bu yüzden Performance'taki tıklama seçili kareyi sabitliyor (`pin`). Silinmiş bir düğümün parçası hiçbir şeyi değiştirmiyor (`(removed)`; vurgu `STALE_NODE` döner) |
| Sekme değiştirme | M7.3 sekme çubuğunun değiştirmesini kuruyor (başka bir worktree, aynı taban). Burada yalnızca küçük ve yalıtılmış bir `DevTools::show_panel(app, title) -> bool` ve panellerin isteği (`Shared.show`, Events → Elements) var; sekmeye tıklama dinleyicisi yok, M7.3'ünkiyle çakışırdı. Ortak kayda dokunuş: `Session.titles`, panellerin `mount`'u, tekerlek ve `follow` sırası (`lib.rs`), `panels/mod.rs`'te modüller ve `Shared.show`, `ui.rs`'te `monitors.css`. Birleşirken M7.3'ün sekme tıklaması `activate`'i çağırmalı |
| Events | Sütunlar Time / Type / Target. Zaman turun zamanı (saniye, üç ondalık), tür DOM adı (`click`, `focus`, `input`…), hedef bağlantı; varsayılanı engellenen olay işaretli ve "default prevented" notlu |
| Performance | Üstte zaman çizelgesi: sığan en yeni kareler, her biri aşamalarına göre renklenmiş bir çubuk (`linear-gradient`, alttan stil, layout, display list, raster); ölçek en uzun kare ama en az 16,7 ms (bütçe çizgisi). Çubuğa tıklamak o kareyi seçiyor, en yenisine tıklamak yeniden en yeniyi izletiyor; halkanın düşürdüğü seçili kare en yeniye bırakıyor. Altta seçili karenin aşamaları ve toplamı, sonra seçili düğüm o karede değiştiyse "Why … changed": `ChildLayout` zinciri boyunca girintili (`div#list` ← `p#a` ← `"changed"` metin değişti), sonra karenin bütün değişiklikleri. Çizelgenin genişliği DevTools'un karesinden okunuyor; daralınca sonraki karelerden az çubuk sığıyor |
| Console | Düzey düğmeleri Errors / Warnings / Info / Verbose (Chrome'un varsayılanı: Verbose kapalı); süzme halkanın toplamı değişince ya da düğmeye basılınca yeniden. Satır düzeyin rengiyle. Kayıtta zaman yok (`LogRecord`'da alan yok); sözleşmeye eklemek gerekmedi, plan istemiyor |
| Resources | Sütunlar Name / Type / Status / Size / Time. Tür türe göre genel (`image`, `stylesheet`, `font`; `match` her türü adlandırıyor, `m7/linked-stylesheets`'in stil sayfası istekleri kendiliğinden görünür). Boyut Chrome'un ağ paneli gibi 1000 tabanlı (`999 B`, `1.2 kB`, `2.5 MB`), bekleyen ve bulunamayan için `—` |
| Accessibility | Seçili düğümün özellikleri (Name, Role, Value, Checked/Selected/Expanded, Level, Disabled, Focusable, Focused) ve ağaçtaki yeri: atalar, düğüm (seçili), çocukları. Ağaçta olmayan düğüm için "… is not in the accessibility tree; the nearest node above it is:" ve en yakın atası. Bir bulgu: düğmenin metni adıdır, ağaçta çocuk değil (`StaticText` yok). Ağaç seçim ya da karelerin toplamı değişince yeniden okunuyor |
| CSS | Yalnızca "Supported": sabit yükseklik ve flex, düz kenarlık (bütçe çizgisi düz, kesikli kenarlık "Later"), `linear-gradient` duraklarıyla, `box-shadow` (seçili çubuk) |
| Altın görüntüler | `events.png` (sayaca üç tıklama), `performance.png` (`#count` seçili, metni değişti), `console.png` (dört düzey, Verbose gizli), `resources.png` (yüklenen, bulunamayan, bekleyen), `accessibility.png` (`Artır` düğmesi). Aşama süreleri ölçülüyor, sabit değil: test son kareden önce `.ms` metinlerinin ve çubukların üstüne aynı değerleri yazıyor (`freeze_durations`); panel satırı yalnızca gösterdiği değişince boyadığı için sonraki tur onlara dokunmuyor. Reddedilen: süreleri görüntünün dışında bırakmak (aşamaların satırları ve çizelge hiç görünmezdi). Sekme çubuğu artık altı sekme: `elements-open.png` ve `elements-picked.png` yeniden üretildi (M7.3 ile birleşirken yeniden üretildi) |
| Testler | `crates/erk/tests/records.rs`: kareler zamanlarıyla; olay `tick`'ten önce `None`, sonra turun zamanı, sonraki tura kalan sonraki turun; yeni `each_cause_names_the_frame_that_shows_it`; bütün `CauseRecord`'lar kare numarasıyla. `crates/erk-devtools/tests/monitors.rs` (14): her panelin sekmesi var ve yalnız görünüyor; olaylar turun zamanıyla; olayın hedefi Elements'te seçiliyor (kapalı atasının altındaki düğüme gidiliyor, sayfa vurgulu); silinen hedef hiçbir şey seçmiyor; liste yalnızca ekrandaki satırları tutuyor, sonu izliyor, tekerlekle bırakıyor, `top` kaydırma artığı kadar itiliyor ve filtrelerin üstündeki tekerlek kaydırmıyor; Console düzeyleri; Resources türe göre; Performance aşamaları ve nedenleri; seçili düğümün zinciri girintili; çubuk kareyi seçiyor ve en yenisi bırakıyor; halkanın düşürdüğü seçili kare; çizelgeye sığan çubuklar ve daralınca azalması; Accessibility özellikleri (değer, düzey dahil) ve yeri; ağaçta olmayan düğüm. Birim: `size`, çubuğun gradyanı, çubuk yükseklikleri ve bütçe. `tests/golden.rs`'e 5 altın görüntü; `devtools.rs` altı sekmeyi bekliyor |
| Mutasyonlar (`erk`) | 8 mutasyonun 8'i yakalandı: `stamp`'in zaman koymaması; zamanlı olayların üstüne yazması; turun damgalamaması; nedenlerin son gönderilen kareyle adlanması; karenin zamansız olması; neden kaydının kareyi düşürmesi; karenin gönderilince numaralanmaması; gönderim başına iki kez sayılması |
| Mutasyonlar (`erk-devtools`) | Son durumda 52 mutasyonun 52'si yakalandı. İlk turda 51: kaçan, seçili düğüm karede değişmese de "Why … changed" başlığının çıkmasıydı (test boşluğu); testine karede değişmeyen bir seçim eklendi. Mutasyondan önce hiçbir şeyi değiştirmeyen kod silindi: panellerin yeni belgede sıfırlanması (yeni belge seçimi boşaltıyor, o da satırları yeniden okutuyor) ve turu henüz gelmemiş olayın `…` zamanı (DevTools sayfayı turundan sonra izlediği için hiçbir satır onu göstermiyordu). Yakalananlar: listenin sonu izlememesi, yukarı kaydırınca izlemeyi bırakmaması, bir satır elemanı eksik, parçanın düğümünün satırınkine yeğlenmemesi, satırın düğümünün yok sayılması, girintinin olmaması, satırın yalnızca ilk kez boyanması, satırların kaydırma artığı kadar itilmemesi, tekerleğin her yerde ya da hiç kaydırmaması; silinmiş düğümün seçilmesi, seçilenin vurgulanmaması, Elements'in düğüme gitmemesi, Events'in Elements'e götürmemesi, her panelin götürmesi, Performance'ın karesinde kalmaması; düğüm adında id'nin ve sınıfların düşmesi, `focus`'un `blur` adlanması, zamanın milisaniye yazılması, engellenen olayın işaretsiz ve notsuz kalması; Verbose'un varsayılan açık olması, düğmenin süzmeyi yenilememesi, yeni satırların süzülmemesi, düğmelerin yanmaması, hataların uyarı sayılması; bekleyenin bulunamayan gösterilmesi, kB'nin 100 bayttan başlaması, MB olmaması; çubuğun en yeniyi de sabitlemesi ya da hiçbir şey seçmemesi, düşürülen seçili karenin kalması, bir çubuk eksik sığması, seçili çubuğun işaretsiz kalması, raster'ın karenin süresine girmemesi, zincirin seçili düğümde durması ve girintilenmemesi, satırların yeniden okunmaması, genişliğin karesinden okunmaması, sabitlemenin izlemeye devam etmesi; en yakın atanın, ataların, çocukların, değerin, düzeyin olmaması, ağacın yeni karede yeniden okunmaması, "Select a node" notunun olmaması; panellerin Elements'ten önce izlemesi, panelin gösterme isteğinin yok sayılması, `show_panel`'in ilk paneli göstermesi |
| Muhafızlar | Yeni muhafız yok (bu adım yeni bir mimari sınır getirmiyor). Bu makinede Git Bash ile geçenler: `check-devtools-deps.sh` (paneller yalnızca `erk`'i kullanıyor), `check-no-listening.sh`, `check-binding-deps.sh`, `check-core-io.sh` (zaman host'un `now_ns`'inden), `check-css-support.sh`, `check-renderer-surface.sh`, `check-no-js-engine.sh`, `check-invalidation-deps.sh`, `check-dom-rc-ban.sh`, `check-ffi.sh`, `check-style-unsafe-surface.sh`, `check-bindings-no-rust.sh`, `check-binding-coverage.sh`; commit mesajları `check-commit-messages.sh` ile |
| M7.3 ile birleşme | Sekme sırası M7.3'ün paneller kaydında: Elements, Styles, Computed, Layout, sonra Monitors'un beş sekmesi (dokuz). Tek `Session::activate(own, title)`: sekme tıklaması, `show_panel` ve panellerin isteği (`Shared.show`) onu çağırıyor; `Session.titles` düştü, başlıklar `frame.titles`'ta. İki liste kaldı: Elements ve Styles'ın `lines.rs`'i, Monitors'un `list.rs`'i; birleştirmek bu birleşmenin işi değil. Dokuz sekme 640 px'te sığmıyordu (sekme 12 px dolgu, çubuk ~694 px): dolgu 8 px'e indi, çubuk ~622 px; varsayılan 900 px'lik pencerede her sekmenin sığdığını `every_tab_fits_in_the_default_window` sınıyor (dolgu 24 px mutasyonuyla kırıldı). Daha dar pencerede son sekmeler Chrome'un taşma menüsünden önceki gibi kesiliyor; taşma menüsü sonra. Stil sayfaları DevTools'un belgesinde tek: `monitors.css`'in `.target`, `.property` (sabit genişlik) ve `.name` kuralları Styles ve Computed satırlarına, `layout.css`'in `.layout`'u (tam panel, mutlak) Performance'ın `swatch layout`'una uyuyordu; Computed'da değerler kesildi, Performance'ta Layout'un rengi paneli kapladı. Üç kural `.table`'ın altına alındı, aşama renkleri `stage-*` adlarına geçti. Altın görüntülerin hepsi yeniden üretildi; araç çubuğunun altında birleşmeden önceki hallerine bayt bayt eşitler, fark yalnızca sekme çubuğu. Birleşik `activate`'te 6 mutasyonun 6'sı yakalandı: etkin başlığın yazılmaması, hep ilk sekme, `show_panel`'in `false` dönmesi, panelin isteğinin, sekme tıklamasının ve çerçevenin değişmesinin yok sayılması. Reddedilen: sekme yazısını küçültmek (12 px Chrome'unkiyle aynı) |
| Açık kalan | Karenin gönderimde numaralanmasının pencerede (raster boyarken hazırlanan kare) ayrı sınanması: ekransız testte gönderim ile boyanma aynı turda, ikisi ayırt edilemiyor; pencere testleri yalnızca CI'da (`ERK_WINDOW_TESTS=1`). Log kaydında zaman yok. Paneller DevTools açıkken her turda sayfayı izliyor; görünmeyen panel de kayıtları okuyup satır elemanlarını güncelliyor (`display: none` altında, kare çizilmiyor). Yalnızca görünen paneli izletmek B22 ölçülünce değerlendirilir |

### M7.5 öncesi

| Konu | Not |
|---|---|
| İnceleme raporları | Başlarken `docs/reviews/`'ta izlenmeyen rapor yoktu |
| Sözleşme | p1-contract §6'ya "Bağlı stil sayfaları": hangi `<link>` istenir, URL, sıra, gelene kadar boş sayfa, MIME, yüklenemeyen sayfa, bugün olmayanlar. §8.1: eşleşen kuralın kaynağı bağlı bir sayfa olabilir (`RuleOrigin::Linked { element, href, line, column }`) |
| Yol | Sayfaların metni `Resources`'ta (`erk_style::LinkedSheets`, URL'den metne); stil onu her karede okur: `Restyler::restyle` de kâhin `StyleEngine::style_at` de aynı `LinkedSheets`'i alır. Her bağlı `<link>`, metni gelmemişse boş bir sayfa olarak kaskadda yerini tutar: metnin gelmesi, değişmesi ya da yüklenememesi sayfa sayısını değiştirmez, sayfa `<style>`'ın metni değişmiş gibi Stylo'nun sayfa geçersizleştirmesiyle değiştirilir (M5.3). Sayfa eklenip çıksaydı her geliş her şeyi baştan stillerdi. Reddedilen: metni belgeye (`erk-dom`) koymak; kaynak belgenin değil host'un verisi, ve belgeyi değiştirmeyen bir yükleme değişiklik günlüğüne sahte bir değişiklik yazardı |
| Revizyon | Bir sayfanın gelişi `Resources`'un revizyonunu (layout'u ve şekillendirme önbelleğini geçersiz kılan; görüntüler ve fontlar) artırmıyor; `LinkedSheets`'in kendi revizyonu var, yeniden stilleyici ve sayfanın "hiçbir şey değişmedi" kısa yolu ona bakıyor. Sayfa yalnızca stilleri değiştirir; neyin yeniden yerleşeceğini stillerin hasarı söyler. Görüntü gibi revizyonu artırmak her gelişte bütün layout'u atardı |
| Sıra ve Chrome kâhini | `crates/erk/tests/rules/linked.html` ve üç sayfası (`linked-a.css`, `-b`, `-c`): `<head>`'de ve `<body>`'de `<style>`'larla karışık bağlantılar, aynı sayfaya iki bağlantı, büyük harfli `rel`, bir `<div>`'in içinde bağlantı, sayfanın içinde `@media`. M7.1'in kâhini yalnızca hangi kuralların eşleştiğini söylüyordu; kaskadın sırasını Chrome vermiyor. Yakalama artık her elemanın hesaplanmış `color`'unu da yazıyor (hangi sayfanın kazandığı); `selectors.chrome.txt` aynı Chrome'la (159.0.8154.113) yeniden yakalandı, eşleşen kurallar aynı kaldı, yalnızca renk satırları eklendi. İlk karşılaştırmada iki sayfada da fark çıkmadı. Başsız Chrome `--allow-file-access-from-files` ile `file://` bağlı sayfaların `cssRules`'ını okuyabiliyor; yakalama sayfaları kopyanın yanına koyuyor |
| Yüklenemeyen sayfa | Yanıtsız, `missing` ya da reddedilen (MIME `text/css` ya da boş değil) sayfa boş kalır ve Erk'in öteki uyarıları gibi `App::log`'a Warning gider. Eksik bir görüntü bugün log'a gitmiyor, eksik bir sayfa gidiyor: sayfası olmadan çizilen bir uygulama host'un bilmesi gereken bir şey |
| Planda olmayan kararlar | (1) `RuleOrigin` artık `Copy` değil: `Linked` bir `String` (`href`) taşıyor, üç katmanda da (`erk-style`, `erk-renderer`, `erk`). Reddedilen: `href`'i kaynağa koymayıp host'a elemanın özniteliğini okutmak; öznitelik karenin ardından değişmiş olabilir, kural ise karedeki sayfanın. (2) `alternate` sayfalar istenmiyor (Chrome'da varsayılan olarak kapalı). `media` ve `disabled` öznitelikleri bugün okunmuyor; `<style>`'ın `media`'sı da okunmuyordu. (3) BOM atılıyor, geçersiz UTF-8 U+FFFD oluyor; `@charset` ve başka kodlamalar yok |
| Açık sorular | (1) Bağlı sayfadaki göreli `url()`: Chrome sayfanın URL'sine göre çözer, Erk yazıldığı gibi ister (host belgeye göre çözer). Sayfanın URL'sini Stylo'ya taban vermek mutlak bir URL ister, `href`'ler ise çoğunlukla göreli. (2) `@import`: Stylo'ya yükleyici verilmiyor, yok sayılıyor. (3) WPT koşucusu (`erk-wpt`) yalnızca görüntü sunuyor; stil sayfası da sunarsa sonuçlar değişir ve beklentiler yeniden yazılır: ayrı bir iş |
| Testler | `crates/erk/tests/linked.rs` (7): eşzamanlı cevaplanan sayfa ilk karede, kare kâhine eşit; hangi `<link>`'ler isteniyor (büyük harf, `alternate`, `icon`, boş `href`, boşluklar, iki kez aynı URL, gösterilmeyen bir elemanın içinde); yüklenemeyen ve yanlış MIME'li sayfa log'a gidiyor, kalan çiziliyor; sonra (başka iş parçacığından) cevaplanan sayfa yeniden stilliyor, beklerken kare "kaynak bekleniyor" diyor, sonra kâhine eşit; BOM; eşleşen kurallarda `Linked` kaynağı, kırpılmış `href`, satır ve sütun, `<style>` ile karışık sırada; host'un eklediği, `href`'ini değiştirdiği, `rel`'ini bozduğu bağlantı ve yeni belgenin sayfaları yeniden istemesi. `crates/erk/tests/rules.rs`: Chrome kâhini iki sayfada |
| Mutasyonlar | 17 mutasyonun 16'sı yakalandı: bağlı sayfaların kaskada girmemesi; `<style>`'lardan sonraya konması (Chrome kâhini tek başına da yakaladı); `alternate`'in kabulü; `rel`'in büyük-küçük harfe duyarlı okunması; `href`'in kırpılmaması; eksik sayfanın log'a gitmemesi; her MIME'nin kabulü; MIME parametresinin (`; charset=utf-8`) reddi; BOM'un kalması; yeniden stilleyicinin sayfaların revizyonuna bakmaması; bağlantının özniteliklerinin sayfaları yeniden okutmaması; sayfanın kısa yolunun gelen sayfayı görmemesi; kaynağın `Style` diye verilmesi; yeni belgenin sayfaları tutması; bekleyen isteklerde sayfaların sayılmaması; kâhinin bağlı sayfalar olmadan stillemesi. Kalan biri eşdeğerdi: URL listesinde tekrarı elemek (`Resources` istenen URL'yi zaten bir kez istiyor); eleme kaldırıldı |

### M7.5

| Konu | Not |
|---|---|
| İnceleme raporları | Başlarken `docs/reviews/`'ta izlenmeyen rapor yoktu |
| Kapsam | Bu adımda motorun payı: ilk iki madde. Üçüncü madde (dosya izleme yardımcısı ve `erk-shell --watch`) M7.2'yi bekliyor: yardımcı `erk-devtools`'ta duracak ve crate M7.2'de kuruluyor. C-ABI (`erk_resource_changed`, ABI 22) M7.6'da |
| Sözleşme | p1-contract §6'ya "Değişen kaynak": `Context::resource_changed(url) -> bool`, yeni istek kimliğiyle yeniden istek, cevap gelene kadar eski içerik, stil sayfasının artımlı yeniden stillenmesi ve korunan durum, görüntünün yeniden çözülmesi, gelmeyen cevap, bilinmeyen URL ve font yüzleri, HTML'in `load_html` ile yeniden yüklenmesi |
| Yol | `Resources::renew(url)` URL'yi belgenin istediği bir bağlı sayfa ya da görüntü olarak tanır ve bir sonraki karede (`Engine::prepare_marked`) yeni bir istekle sorar; aynı karede birkaç kez söylenen değişiklik bir istek olur (bir izleyici tek kaydetmeyi çoğu zaman birkaç olay olarak görür). Sayfanın yeni metni M7.5 öncesinin yolundan geçer: `LinkedSheets`'te yerini değiştirir ve Stylo'nun sayfa geçersizleştirmesiyle yalnızca eski ve yeni kurallarının eşleşebileceği elemanlar yeniden stillenir. Belgeye dokunulmadığı için odak, seçim, değerler ve kaydırma zaten durur. Görüntünün cevabı ilk yüklemedeki gibi `Resources`'un revizyonunu artırır, layout yeniden yapılır. Reddedilen: değişen sayfayı çıkarıp yeniden eklemek; sayfa sayısı değişir ve her şey baştan stillenirdi |
| Bekleyen istekler | `pending` artık bekleyen isteklerin kendisinden (`by_id`) hesaplanıyor: yeniden istenen bir sayfa da kare "kaynak bekleniyor" desin diye. Bağlı sayfaların "bekleniyor" bayrağı bu yüzden gereksizleşti, `sheets_asked` bir kümeye döndü |
| Planda olmayan kararlar | (1) Aynı URL'nin cevabı gelmemiş eski isteği yenisiyle unutuluyor: geç gelirse değişiklikten önceki içeriği taşır ve yenisinin üstüne yazardı. İlk mutasyon turundan sonra fark edildi ve test edildi; sözleşmeye de yazıldı. (2) Font yüzleri yenilenmiyor: belgeler arasında saklanıyorlar (§6.2), ve değişen bir yüz şekillendirme önbelleğini ve bütün metni geçersiz kılar; hot reload'un ihtiyacı değil. (3) Bilinmeyen URL için `false`: host'un izleyicisi belgenin istemediği dosyaları da görebilir, hata değil |
| Lane A'ya | `RuleOrigin` M7.5 öncesinde `Copy` olmaktan çıktı (`Linked` bir `href` taşıyor); onu kopyalayan kod `clone` ister |
| Testler | `crates/erk/tests/reload.rs` (6): bir alana yazılan metin, odak (odak ve bulanıklaşma olayları sayılıyor), seçim (Ctrl+C'nin kopyaladığı ve sonraki tuşun seçimi değiştirmesi) sayfa değişince duruyor, değişen sayfanın kuralları uygulanıyor, kare kâhine eşit, art arda iki bildirim tek istek; 100 paragraflık sayfada değişen sayfanın kurallarının eşleştiği 3 paragraf stilleniyor, öteki sayfanınkiler ve geri kalanı değil, aynı metin yeniden 0; değişen görüntü yeniden çözülüyor ve yeni boyutuyla yerleşiyor; yeni metin gelene kadar eski sayfa duruyor ve kare bekliyor, iki bekleyen yenilemenin eskisi geç gelince yenisi kalıyor; artık yüklenemeyen sayfa düşüyor ve log'a gidiyor; istenmemiş URL, font ve yeni belgeden önceki değişiklik istenmiyor. `crates/erk-style/tests/restyle.rs`: değişen bağlı sayfa yalnızca kurallarının eşleşebileceğini stilliyor (stillenen 6, okunan 11), aynı metin 0, sayfa gidince 6 |
| Mutasyonlar | 14 mutasyonun 14'ü yakalandı: `renew`'in sayfaları, görüntüleri yok sayması; her URL'yi görüntü sayması; her bildirim için yeniden istemesi; yeni isteğin hatırlanmaması; sayfanın görüntü olarak istenmesi; yeni belgenin eski yenilemeleri tutması; yenilemenin bekleyen sayılmaması; motorun değişikliği işaretlememesi; karenin yeniden istememesi; sayfanın kısa yolunun değişen sayfayı görmemesi; her sayfanın, değişsin değişmesin, değiştirilmesi; değişen sayfanın her şeyi baştan stilletmesi; eski yenilemenin geç cevabının hâlâ cevap sayılması. İlk turdan önce iki test eksiği bulundu ve kapatıldı: aynı karede iki bildirim ve yeni belgeden önceki bildirim |

### M7.5 (dosya izleme)

| Konu | Not |
|---|---|
| İnceleme raporları | Başlarken `docs/reviews/`'ta izlenmeyen rapor yoktu |
| Taban | Dal (`m7/watch`) M7.2'den sonraki `main` ile birleşmemiş #182'nin (`m7/linked-stylesheets`, `resource_changed`) üstünde. PR #182 birleşince açılır (yığılmış dal kuralı) |
| Sözleşme | `erk`'in genel API'sine bir şey girmedi: izleme host'un, `resource_changed` ve `load_html` zaten var (p1-contract §6, "Değişen kaynak"). Sözleşme commit'i gerekmedi |
| Yardımcı | `erk_devtools::watch`: `Watcher` (`watch(path)`, `poll(now_ns) -> Vec<PathBuf>`, `next_poll()`), `Stat` (bir yolun `Stamp`'i: uzunluk ve değişme zamanı) ve dosya sistemininki `Files`. Saat host'tan gelir (`now_ns`), dosya bilgisi `Stat`'tan: testler ne uyur ne de diske dokunur (biri dışında, `Files`'ın kendisi). İş parçacığı yok, platform izleyicisi yok; host kendi döngüsünden çağırır. Dosyaları en çok `INTERVAL`'da (250 ms, karar 5) bir okur; aradaki çağrılar hiçbir şey okumaz. Yardımcı yalnızca hangi yolların değiştiğini söyler, `erk`'i çağırmaz: yolun hangi URL olduğunu ve HTML mi kaynak mı olduğunu yalnızca host bilir (karar 5'in "değişeni `resource_changed` ile bildirir" cümlesi böylece host'un payı) |
| Tek kaydetme bir değişiklik | Bir dosya, yeni hali iki yoklamada üst üste aynı görülünce bildirilir. Editörler kaydetmeyi çoğu zaman birkaç yazmayla ya da başka bir dosyaya yazıp eskisinin üstüne yeniden adlandırarak yapar: aradaki bir yoklama yarım bir dosyayı ya da hiç dosya olmadığını görür ve hemen bildirseydi sayfa önce bozuk ya da sayfasız çizilir (eksik sayfa log'a uyarı da yazar), sonra değişiklik bir daha bildirilirdi. Bedeli gecikme: bir kaydetme 250–500 ms sonra görünür. İki yoklama arasındaki yazmalar zaten tek bir hal olarak görülür. Durmadan yazılan bir dosya yazma bitene kadar bildirilmez |
| Reddedilenler | (1) Platform izleyicisi (`notify` crate'i; inotify, ReadDirectoryChangesW, FSEvents): yeni bağımlılık ve üç platform yolu, olayları da yine birleştirmek gerekir; sayfanın birkaç dosyası için yoklamanın bedeli yok (karar 5). (2) Arka planda uyuyup `AppHandle::post` ile bildiren bir iş parçacığı: uygulamadan sonra bir aralık daha yaşar ve testi saate bağlar. (3) Değişikliği hemen bildirmek (yerleşme beklemeden): yukarıdaki yarım kaydetme. (4) İçeriği karşılaştırmak (özet): her yoklamada her dosyayı, görüntüleri de okumak. Uzunluk ve değişme zamanı yetiyor; zamanı kaba dosya sistemlerinde (FAT'ta 2 sn) aynı saniyede aynı uzunlukta iki kaydetmenin ikincisi kaçar (açık kalan) |
| `erk-shell` kaynakları | Kabuğun sağlayıcısı bugüne kadar yalnızca görüntü veriyordu; #182'den sonra bağlı stil sayfaları da host'tan gelir ama kabuk vermiyordu. Artık sayfanın dizininden stil sayfası da veriyor (`text/css`), aynı sınırlarla (göreli URL, dizinin dışı yok); font yine yok (sistemin fontları, §6.2). Ekran görüntüsü kipi de bağlı sayfaları çiziyor |
| `erk-shell --watch` | Sağlayıcı `--watch`'ta verdiği her URL'yi ve çözülmüş dosyasını not eder; kabuk her turdan sonra yeni notları izlemeye alır ve yoklar. Değişen stil sayfası ya da görüntü, sayfanın onu adlandırdığı her URL için `resource_changed`; değişen HTML `load_html` ve sayacın düğümlerinin yeniden bulunması. Okunamayan HTML (silinmiş) belgeyi olduğu gibi bırakır ve log'a uyarı gider; yeniden yaratılınca yüklenir. Aynı yoklamada HTML ile bir kaynağın birlikte değişmesi özel bir yol istemiyor: yeni belge kaynağı henüz istemediği için `resource_changed` `false` döner, yeni belge onu zaten baştan ister. Bayrak `--cpu`/`--gl` ile birleşir, `--help` (yeni) bayrakları listeler, README'nin kabuk bölümünde |
| Döngü | Pencere `--watch`'ta `run` yerine kabuğun kendi döngüsünde `pump(Some(bekleme))` ile sürülür; bekleme yardımcının bir sonraki yoklamasına kadar (`next_poll`), girdi gelirse daha erken döner. `run` pencere kapanana kadar dönmez, boştayken de tur yoktur: `on_turn` kancası boştaki bir pencerede hiç çağrılmaz, dosyayı da kimse okumaz. `--watch`'sız pencere `run` ile aynı kalır. Döngü (`watch::drive`) pompayı ve saati parametre alıyor; testte ekransız bir uygulamayı tikleyen sahte bir pompa ve elle ilerleyen bir saatle koşuyor |
| Testler | `crates/erk-devtools/tests/watch.rs` (9): değişmeyen dosya hiç bildirilmiyor; değişen dosya yeni hali iki yoklama tutunca bir kez, iki dosya izlenme sırasıyla; iki yoklama arasında beş yazma bir değişiklik; yoklamanın ortasına düştüğü kaydetme ve yeniden adlandırarak kaydetme (bir yoklama dosyasız) bir değişiklik; silinen dosya bir kez, yeniden yaratılınca bir kez daha; henüz olmayan dosya yaratılınca; yeniden izlemek bekleyen değişikliği kaybetmiyor ve dosyayı ikilemiyor; dosyalar aralık geçmeden okunmuyor, ilk yoklama hemen okuyor; diskte (`Files`) aynı uzunlukta sonraki zaman, aynı zamanda başka uzunluk, silme. Belge örneği (doctest) de bir değişikliği sınıyor. `erk-shell` (`watch.rs`, 4): diskte CSS değişince sonraki kare yeni kuralı çiziyor, alanın değeri ve odağı duruyor (aynı belge, yazılan harf alana gidiyor), aynı metinle yeniden kaydetmek bir şey bozmuyor; HTML değişince belge yeniden yükleniyor, eski düğümler gidiyor, sayaç yeni belgede çalışıyor, yeni belgenin sayfası hâlâ izleniyor; okunamayan HTML belgeyi bırakıp uyarıyor; döngü yoklamaya kadar bekliyor, değişikliği gösteriyor ve pencere kapanınca duruyor. `resources.rs`: stil sayfası `text/css` ile veriliyor, font verilmiyor, not eden sağlayıcı çözülmüş dosyayı yazıyor ve dizinin dışını yazmıyor. `main.rs`: `--watch`'ın birleşimleri ve reddedilenler, `--help`; `tests/screenshot.rs`: gerçek ikili `--help`'i 0 ile ve her bayrakla yazıyor |
| Mutasyonlar (yardımcı) | 11 mutasyonun 11'i yakalandı: yerleşmenin beklenmemesi (değişen hal ilk yoklamada bildiriliyor); aralığın yok sayılması, iki biçimde (sınır denetimi yok, aralık 0); ilk yoklamanın beklemesi; yeniden izlemenin bekleyen değişikliği sıfırlaması ve dosyayı ikilemesi; son görülen halin tutulmaması; yeni izlenen dosyanın değişmiş sayılması; değişenlerin ters sırada verilmesi; `Files`'ın uzunluğu ve değişme zamanını ayrı ayrı yok sayması. İkileme mutantı ilk yazılan testten kaçacaktı (yeniden izlenen dosyanın yalnızca bekleyen değişikliği sınanıyordu); test bir sonraki değişikliğin bir kez bildirildiğini de sınayacak şekilde genişletildi, mutasyon turundan önce |
| Mutasyonlar (`erk-shell`) | 23 mutasyonun 22'si yakalandı: stil sayfalarının verilmemesi; MIME'siz verilmesi (Erk boş MIME'yi kabul ettiği için yalnızca sağlayıcının birim testi yakalıyor); hiçbir şeyin not edilmemesi; `recording`'in not defterini bırakması; `open`'ın onu sağlayıcıya vermemesi; verilen dosyanın izlenmemesi; URL'lerin tutulmaması; HTML'in izlenmemesi; HTML değişikliğinin yok sayılması; sayacın yeni belgede kurulmaması; okunamayan HTML'in sessiz kalması; `resource_changed`'in çağrılmaması; döngünün hiç beklememesi, pencere kapanınca durmaması, turdan sonra izlemeyi çağırmaması; `--watch`'ın yok sayılması ve iki kez kabulü; iki çizim bayrağının kabulü; `--gl`'nin kaybolması; `--help`'in tanınmaması ve hiçbir şey yazmaması; `--screenshot`'ın tanınmaması. Kalan biri Windows'ta eşdeğer: sağlayıcının çözülmüş yol yerine köke eklenmiş yolu not etmesi. Kök `\\?\` önekli (canonicalize) ve Rust böyle bir yola eklerken `..`'yu kendisi çözüyor; Linux'ta aynı test (`a_recording_provider_notes_each_served_url_and_its_file`) farkı görür. Davranışta da fark küçük: bir dosyanın iki yazımı iki kayıt olur ve ikisi de kendi URL'si için `resource_changed` der. Yazarken eşdeğer olduğu görülen üç parça hiç commit'lenmedi: URL listesinde tekrar denetimi (liste küme oldu), HTML yeniden yüklendikten sonraki erken dönüş (yeni belge kaynağı henüz istemediği için `resource_changed` zaten `false`), sayfa yolunun `canonicalize`'ı (izleyici verilen yolu karşılaştırıyor; HTML sağlayıcıdan geçmiyor) |
| Muhafızlar | Yeni muhafız yok: yeni bağımlılık yok, çekirdeğe dokunulmadı. Yerelde koşanlar: `check-devtools-deps.sh`, `check-binding-deps.sh`, `check-core-io.sh`, `check-no-listening.sh` (yardımcı soket açmıyor; dosya okuması host tarafında, `erk-devtools`'ta), `check-commit-messages.sh`; hepsi geçti |
| Sınanmayan yol | Gerçek pencerede `pump` döngüsü (`window`'un saati ve `app.pump(Some(wait))` çağrısı) yerelde koşmadı: pencere testleri gerçek girdi kullanıyor ve yalnızca CI'da açılıyor, `--watch` için bir pencere testi yok. Döngünün kendisi sahte pompayla sınanıyor; pencereye özgü kalan iki satır. Elle denemesi M7.7'nin elle kabulüne |
| Açık kalan | (1) Sayfa yüklenirken eksik olan bir stil sayfası ya da görüntü izlenmiyor: sağlayıcı yalnızca bulduğu dosyayı not ediyor (yolu çözmek için dosyanın olması gerekiyor). Sonradan yaratılırsa sayfa yeniden yüklenince gelir. (2) Kaba zamanlı dosya sistemlerinde aynı saniyede aynı uzunluktaki ikinci kaydetme (yukarıda). (3) Bağlı sayfanın içindeki `url()` ve `@import` M7.5 öncesinin açık soruları; izlenen dosyalar yalnızca belgenin doğrudan istedikleri. (4) M8'in `erk dev`'i bu yardımcının üstüne kurulur (karar 5) |

### M7.6

| Konu | Not |
|---|---|
| İnceleme raporları | Başlarken `docs/reviews/`'ta izlenmeyen rapor yoktu |
| Sözleşme | Önce p1-contract (ayrı commit): §6 `erk_resource_changed(app, url, &asked)`; §7 işlev tuşları `ERK_KEY_F1`–`ERK_KEY_F24` (14–37), olaylarda ve `erk_app_input`'ta; §8.1 DevTools'un C-ABI'si (`erk_devtools_enable`, `erk_devtools_toggle`, DevTools'un uygulamasının sayfadan aldıkları, callback içinden açıp kapatma); §10 v0.22 |
| Açık soru 1: kütüphanede DevTools | Karar: DevTools kütüphanede her zaman var, çalışma zamanında kapalı; `erk-ffi`'nin bir cargo özelliği değil. Ölçüm (bu makinede, Windows, `cargo build --release -p erk-ffi`, aynı oturum): DevTools'suz (`cf960c8`'in üstünde, sözleşme commit'i) `erk_ffi.dll` 25.366.528 bayt, DevTools'la 25.474.048 bayt (ABI 22'nin son hali ölçümün sonunda yeniden derlendi): +107.520 bayt, %0,42. Planın ölçütü (en çok %10) ve CI bütçesi (27.805.747, `.github/size-budget.txt`) rahatça içinde; bütçe değişmedi. Linux'taki `liberk_ffi.so` yalnızca CI'da ölçülüyor (`wheel-linux`). Reddedilen: cargo özelliği. Wheel'ler ve npm paketleri tek bir önceden derlenmiş kütüphane taşıyor; özellik ya iki kütüphane (bir "geliştirme" sürümü, iki paket, iki CI işi) ya da aynı ABI sürümü altında kimi kütüphanede `ERK_ERR_NOT_FOUND` dönen işlevler demekti; %0,4 için ikisi de pahalı. Kapalı DevTools'un çalışma anı payı yok: kancalar (`intercept_input`, `on_turn`) yalnızca `erk_devtools_enable` çağrılınca bağlanıyor |
| B1–B11 | Bu adımda koşulmadı. B1–B11 `erk`'in `bench` örneğini ölçüyor; M7.6 `erk`'e, `erk-renderer`'a ve `erk-devtools`'a dokunmuyor (fark yalnızca `erk-ffi`'de), yani ikili aynı ve aynı oturumda iki koşu yalnızca makinenin gürültüsünü ölçerdi (M7.0'ın notu: aynı ikilinin tur medyanları %50–100 oynuyor). Planın asıl sorusu, kirlenme nedenlerinin kaydının gözlemci yokken bir şey harcamaması, M7.1'in kodunun M7.1 öncesine karşı ölçümünü istiyor; bu makinede o, ikinci bir hedef dizini ya da bu çalışma ağacında geçmiş bir commit'e geçip Stylo'lu iki yayın derlemesi demek. M7.7'nin kabul ölçümlerine bırakıldı (açık kalan) |
| `erk_devtools_enable(app, key)` | `Calls::Loop`: callback içinden `ERK_ERR_REENTRANT` (döngüye kanca koyuyor). `key` her adlı `ERK_KEY_*`; `ERK_KEY_OTHER` tuşsuz (host kendisi açar), `ERK_KEY_CHARACTER` ve bilinmeyen değer `ERK_ERR_INVALID_ARGUMENT`; ikinci çağrı da `ERK_ERR_INVALID_ARGUMENT` (kancalar kaldırılamıyor; `erk-devtools`'ta iki kez `enable` aynı tuşa iki DevTools bağlıyordu, C-ABI bunu baştan reddediyor). DevTools'un yapılandırması sayfanın `ErkConfig`'inden (`ErkApp` artık uygulamanın yapıldığı `Config`'i tutuyor): başlık `DevTools — <başlık>`, ölçek, log düzeyi, gömülü fontlar, GPU/GL, boyut DevTools'un varsayılanı (900×560); `erk-shell`'inkiyle aynı yol. Pencereli mi ekransız mı olduğunu `erk-devtools` sayfanın türünden seçiyor. Reddedilen: yapılandırma yapısı (`ErkDevToolsConfig`); bugün hiçbir host farklı bir boyut ya da başlık istemiyor, sonradan sona eklenen bir yapıyla gelir |
| `erk_devtools_toggle(app)` | `Calls::Document`. Callback dışında doğrudan `DevTools::toggle`, açılamazsa onun durumu. Callback içinde uygulama callback'i çalıştırdığı için ödünç alınmış: çağrı bir bayrağı çeviriyor (`Rc<Cell<bool>>`) ve `ERK_OK` dönüyor, `enable`'ın bağladığı tur kancası turun sonunda açıp kapatıyor; açılamazsa log'a `Error` (`toggle_or_log`). Aynı turda iki çağrı birbirini götürüyor. Ekransız uygulamada `erk_app_input`'un callback'inden gelen çağrı bir sonraki `erk_app_tick`'te yapılıyor. Reddedilen: callback içinde `ERK_ERR_REENTRANT`; host'un kendi "DevTools" düğmesi en doğal kullanım ve o bir tıklama callback'inde |
| `erk_resource_changed(app, url, &asked)` | `Calls::Document` (dosya izleyicisinin haberi çoğu zaman `erk_app_post` ile UI iş parçacığına gelir, yani callback içinden): `Context::resource_changed`, `*asked` belgenin o URL'yi isteyip istemediği. `asked` boşsa çağrı hiçbir şey istemeden `ERK_ERR_INVALID_ARGUMENT` dönüyor (yan etki yok; test bir sonraki karede yeni istek olmadığını görüyor) |
| İşlev tuşları | `ERK_KEY_F1` 14 … `ERK_KEY_F24` 37, ardışık. Olaydaki tuş ve `erk_app_input`'un tuşu tek bir eşlemeden geçiyor (`named_key`, `key_code`); daha önce iki ayrı `match` vardı. 38 ve üstü `ERK_ERR_INVALID_ARGUMENT` (eski test 14'ü geçersiz sayıyordu, 38'e taşındı) |
| `hello.c` | ABI 22; F12 sayfaya gidiyor, `erk_devtools_enable(app, ERK_KEY_F12)`'den sonra gitmiyor, ikinci `enable` reddediliyor, `erk_devtools_toggle` önce `NOT_FOUND` sonra `OK`; `erk_resource_changed` belgenin istemediği bir URL'de `asked == 0`. Bu makinede mingw gcc ile `-Wall -Wextra -Werror` derlenip hata ayıklama kütüphanesine karşı koştu (`ok`) |
| Bağlamalar | Python `devtools_enable/devtools_toggle/resource_changed`, `App.enable_devtools(key=KEY_F12)/toggle_devtools()/resource_changed(url)`; Go `DevToolsEnable/DevToolsToggle/ResourceChanged`, `EnableDevTools()`; Node `devtoolsEnable/devtoolsToggle/resourceChanged`, `App.enableDevTools(key = KEY_F12)/toggleDevTools()/resourceChanged(url)`, `KEY_F1`–`KEY_F24` paketin dışa aktarımında. Sabitler `erk.h`'den üretildi (Go `constgen`, Node `tools/constgen.mjs`; Python cffi ile kendiliğinden). Node paketi 0.22.0. `check-binding-coverage.sh` iki yönde yeşil; bir sarmalayıcıyı bozan ihlal (Python'da `lib.erk_devtools_togglex`) iki yönden yakalandı |
| Bağlama testleri | Go (Go 1.26, mingw gcc): sahnelenmiş dizinde (`stage-go-binding.sh`) `gofmt`, `go vet`, `go test ./...` yeşil. Node (Node 25, Bun): sahnelenmiş dizinde `npm ci --offline` (yalnızca npm önbelleğinden, indirme yok), `tsc --noEmit`, `CC=gcc node build.mjs` (`-Werror`), `node --test` 69 geçti 12 atlandı (pencere testleri), `bun test` 69 geçti. Python: bu makinede cffi ve pytest yok, indirme izni istenmedi; testler yalnızca CI'da koşacak, burada `py_compile` ile sözdizimi denetlendi. Pencere testleri (`ERK_WINDOW_TESTS=1`) koşulmadı |
| Testler (`erk-ffi`) | `src/tests.rs`: işlev tuşları olayda ve girdide kendi değerleriyle (F1, F2, F12, F24; F24+1 reddediliyor); `devtools_opens_on_its_key_and_the_page_never_gets_it` (bağlanmadan F12 sayfanın ve `toggle` `NOT_FOUND`; `CHARACTER`, bilinmeyen tuş, boş uygulama reddediliyor; bağlandıktan sonra F12 açıp kapatıyor ve sayfa yalnızca F11'i görüyor; ikinci `enable` reddediliyor; host açıp kapatıyor); `devtools_without_a_key_leaves_every_key_to_the_page` (F12 de `ERK_KEY_OTHER` da sayfaya); `a_hosts_button_toggles_devtools_at_the_end_of_the_turn` (callback içinde `OK`, açılış tick'te, bir kez; ikinci tıklama kapatıyor; aynı turda iki çağrı birbirini götürüyor; callback içinden `enable` `REENTRANT`); `a_devtools_that_cannot_open_at_the_end_of_a_turn_says_so_in_the_log`; `devtools_follows_the_pages_drawing_path_fonts_and_scale` (`devtools_options` ve `ErkApp`'in tuttuğu `Config`); `a_changed_style_sheet_is_asked_for_again_and_applied_in_place` (ilk ve yeni istek, cevaba kadar eski kural, yeni kural, bilinmeyen URL `0`, boş `asked`, `erk_app_post`'un callback'inden). DevTools'un açık olup olmadığını testler kütüphanenin kendi durumundan okuyor (C'de böyle bir çağrı yok) |
| Mutasyonlar (`erk-ffi`) | 23 mutasyonun 23'ü yakalandı: olaydaki ve girdideki işlev tuşunun bir kayması, olayda işlev tuşlarının `OTHER` verilmesi, F24'ün reddi; ikinci `enable`'ın kabulü; `ERK_KEY_OTHER`'ın `Key::Other`'ı bağlaması; callback içindeki çağrının düşmesi, bayrağın çevrilmek yerine kurulması, tur kancasının her turda açıp kapatması; bağlanmadan `toggle`'ın `OK` dönmesi; başlığın, ölçeğin, log düzeyinin, fontların, GPU'nun, GL'in sayfadan alınmaması, boyutun DevTools'un değil `Config`'in varsayılanı olması, `ErkApp`'in sayfanın `Config`'ini tutmaması; `asked`'ın hep 1 olması, boş `asked`'la yine de yeniden istenmesi; `enable`'ın callback içinden kabulü (test süreci düştü: uygulama ikinci kez ödünç alındı), `toggle`'ın callback içinde `REENTRANT` dönmesi; açılamayan DevTools'un log'a yazılmaması. İlk turda iki mutantı hiçbir test yakalamazdı ve önce testi yazıldı: `ERK_KEY_OTHER`'ın tuşsuz olması (sayfaya `ERK_KEY_OTHER` basılıyor) ve boş `asked`'ın yan etkisizliği; log satırı da ancak tur kancasının gövdesi `toggle_or_log`'a çıkarılınca sınanabildi |
| Mutasyonlar (bağlamalar) | Go 4/4 (`DevToolsEnable`'a kaymış tuş, `DevToolsToggle`'ın hiçbir şey yapmaması, `ResourceChanged`'e başka URL, `EnableDevTools`'un F11'i), Node 4/4 (eklentide kaymış tuş, ters `resourceChanged`, `devtoolsToggle`'ın başka işleve gitmesi, `enableDevTools`'un varsayılanının F11 olması), sahnelenmiş kopyalarda. Python'un testleri bu makinede koşamadığı için mutasyonla denenmedi; Go ve Node'unkilerle aynı durumları sınıyorlar (açık kalan) |
| Muhafız: `check-ffi-deps.sh` | Yeni bir sınır geldi: `erk-ffi` artık `erk-devtools`'a da bağımlı, ve `erk-ffi`'nin bağımlılıklarını şimdiye kadar hiçbir muhafız kısıtlamıyordu. Bağlamalar motora yalnızca `erk`'in API'sinden ulaşmalı; `erk-renderer`'a ya da `erk-dom`'a bir bağımlılık C-ABI'ye `erk`'in korumalarını atlayan bir yol açardı. Muhafız `check-devtools-deps.sh`'in yöntemiyle: `cargo tree -p erk-ffi -e normal,build --target all --all-features --locked --depth 1`, projeden tam olarak `erk` ve `erk-devtools`; adı `erk` ile başlamayan yol bağımlılığı da sayılıyor. CI `guards` job'ında; proje kurallarının C-ABI satırı güncellendi. Yedi kasıtlı ihlalin yedisi yakalandı: `erk-renderer`'a bağımlılık; `erk-dom`'a takma adla (`dom`); derleme bağımlılığı olarak `erk-style`; yalnızca macOS'ta `erk-style`; bir özelliğin arkasında `erk-renderer`; adı `probe` olan, çalışma alanı dışında bir yol crate'i; `erk-devtools`'un düşmesi. Her ihlal önce kilidi güncelledi (`cargo metadata --offline`), böylece muhafızı `--locked` değil ihlalin kendisi düşürdü; geri alınınca geçti. Reddedilen: kabuğun satır içi adımına eklemek; o yalnızca normal bağımlılıklara bakıyor ve adı `erk` ile başlamayan yol crate'ini kaçırıyor. Öteki muhafızlar bu dalda yeşil: `check-ffi.sh` (üç yeni işlev `guard`'dan geçiyor), `check-binding-deps.sh`, `check-devtools-deps.sh`, `check-bindings-no-rust.sh`, `check-no-listening.sh`, `check-binding-coverage.sh` |
| Açık kalan | (1) B1–B11'in M7.1 öncesine karşı ölçümü M7.7'ye. (2) Linux'taki `liberk_ffi.so`'nun DevTools'lu boyutu ilk CI koşusunda okunacak (bütçe 43.117.131). (3) DevTools penceresinin boyutunu ve başlığını seçtiren bir C yapısı yok (sözleşmede yazılı). (4) Python bağlamasının testleri yalnızca CI'da koşacak, mutasyonla denenmedi |

### M7.7

| Konu | Not |
|---|---|
| İnceleme raporları | Başlarken `docs/reviews/`'ta izlenmeyen rapor yoktu |
| Ölçüm programı | `crates/erk-devtools/examples/devtools_bench.rs`, penceresiz, CPU raster, ~36 s. B22: `erk-10000.html`'de B15'in tekerleği; DevTools kapalı, Elements açık, Performance açık; 15 tur, turda onar kare, sıra her turda değişerek. B23: 10 bin elemanlı sayfada açmak, sayfada seçilen düğüme gitmek, ağacı kaydırmak. Süresi alınan şeyin gerçekten olduğu denetleniyor (kaydırma çubuğunun yeri, seçili düğüm, sayfanın pikselleri). Adı `bench` değil: `erk`'in örneği o adı taşıyor ve ikisi aynı `target/<profil>/examples/bench.exe`'ye yazılırdı (birlikte derlenince bağlayıcı LNK1104 ile düştü) |
| B22, ilk ölçüm | Ölçüt tutmadı: DevTools açıkken p95 9,95 → 68,62 ms. İki sebep bulundu, ikisi de düzeltildi. (1) Ekranda olmayan paneller de her karede okunuyordu; gizli Accessibility paneli kaydırılan sayfanın 30 bin öğelik erişilebilirlik ağacını her karede baştan kuruyordu. Artık yalnızca ekrandaki panel okur, öteki açılınca okur. (2) Styles'ın gizli düzenleme alanına her turda `left: -10000px` yazılıyordu. Erk değeri değişmeyen bir stil yazımını da değişiklik sayıyor, bu yüzden DevTools'un penceresi boştaki her turda yeniden hazırlanıp boyanıyordu (2,45 ms). Yer artık yalnızca değişince yazılıyor |
| B22, sonra | Üç koşu (CPU %7–12), p95 kapalı/Elements açık: 9,05/8,86, 8,98/7,35, 8,82/8,14 ms. Fark gürültünün içinde; **ölçüt tuttu** (en çok +1 ms). Performance açıkken p95 30,66, 24,40, 33,86 ms: ölçütü yok, açık kalan (aşağıda) |
| B23 | Dokuz koşu (CPU %1–22), koşuların p95'lerinin ortancası (en az–en çok): açmak **21,5 ms** (20,2–40,0; ölçüt 100), kaydırmanın karesi **13,7 ms** (9,4–26,2; ölçüt 16,7; dokuzun sekizinde altında), düğüme gitmek **16,65 ms** (12,7–24,7; ölçüt 16,7; dokuzun beşinde altında). İlk ikisi tuttu. Düğüme gitmek **sınırda**: ortancası 8,8–14,8 ms, p95'i makinenin o anki haline bağlı. Karar: ölçüt gevşetilmedi, M7 bunun için bekletilmiyor. Tek seferlik bir işlem, kaçan bir kare görünür bir takılma değil; animasyonun karesi gibi üst üste binmiyor |
| B1–B11, M7.1 öncesine karşı | M7.6'dan kalan soru. İki yayın ikilisi (`fcb84ce` ve M7.6 sonrası `main`), dönüşümlü 14 tur: yalnızca **stil** aşaması yavaşlamıştı, B1'de 3,30 → 4,24 ms, B5'te 14 turun 14'ünde. Yerleşim, liste ve raster aynıydı. Sebep DevTools değil, M7.5 öncesinin bağlı sayfaları: host'tan istenecek URL'leri bulmak için değişen her karede bütün belge bir kez daha geziliyordu (düğüm başına bir `Vec`). Stil aşaması o elemanları zaten biliyor ve yalnızca değişebilecekleri zaman okuyor; listeyi artık karenin `Styles`'ı taşıyor, ikinci gezinti yok |
| B1–B11, düzeltmeden sonra | Üç ikili, dönüşümlü 8 tur (makine yüklü, mutlak değerler yüksek), stil aşaması M7 öncesi / düzeltmesiz / düzeltmeli, ms: B1 4,48 / 5,91 / 3,97; B2 4,30 / 6,05 / 4,05; B2b 4,37 / 5,74 / 4,10; B5 4,44 / 6,12 / 4,12; B6 0,98 / 1,69 / 0,98; B7 1,08 / 1,64 / 0,95; B8 4,68 / 5,73 / 4,04; B10 4,73 / 5,24 / 4,04. Kare ortancası B1 13,70 / 14,78 / 11,31, B15 7,07 / 7,25 / 6,26, B20 4,87 / 4,20 / 4,18. B18'in stili M7 öncesinden 0,35 ms yüksek (5,98 / 7,03 / 6,33), gürültünün içinde. Düzeltmeli ikili her turda üçüncü sırada koştuğu için M7 öncesinden hızlı görünmesi bir kazanç sayılmadı; sonuç yalnızca "M7 kareyi yavaşlatmıyor". Açık soru 1'in ikinci ölçütü (kirlenme nedenlerinin kaydı gözlemci yokken ölçülebilir bir şey harcamaz) bununla tuttu |
| Kütüphanenin boyutu, Linux | M7.6'dan kalan: DevTools'la `liberk_ffi.so` 39.901.856 bayt, bütçenin %92'si (43.117.131); `erk_ffi.dll` 25.662.464, %92 (27.805.747). Bütçeler değişmedi |
| README örnekleri | Kabul her dilin README örneğinde F12 istiyor, ama hiçbir örnek DevTools'u etkinleştirmiyordu. C, Python, Go ve Node/Bun örneklerine (ve README'lerdeki kopyalarına) birer çağrı eklendi. Rust'ta karşılığı `erk-shell`: `erk`'in kendi örneği `erk-devtools`'a bağlanamaz (bağımlılık ters yönde) |
| Testler | `a_panel_off_screen_reads_nothing_until_it_shows`, `a_turn_without_a_change_paints_nothing_in_devtools`, `an_open_field_waits_without_painting`; `erk-style`'da `the_styles_name_the_linked_sheets_in_tree_order`, ve `restyle.rs`'in her karesi bağlı sayfaları da tam stille karşılaştırıyor |
| Mutasyonlar | 15 mutasyonun 15'i yakalandı: gizli panellerin okunması, yalnızca gizlilerin okunması; alanın yerinin her turda yazılması (gizliyken ve açıkken), yazılan yerin hatırlanmaması (ikisi), yalnızca bir kez yazılması, alanın hiç gizlenmemesi; bağlı sayfaların listesinin sayfalarla okunmaması, yalnızca bir kez okunması, kareye verilmemesi, tam stilde boş kalması, tekrarların atılması; URL'lerin her karede ya da hiç istenmemesi |
| Elle kabul | `tests/hosts/devtools.ps1`, gerçek fare ve klavyeyle (`mouse_event`, `keybd_event`), Rust (`erk --watch`), C, Python, Go, Node ve Bun'da; **altısı da geçti** (2026-12-31, %125 ölçek). Her host'ta: F12 DevTools'u ikinci pencerede açıyor; seçme kipinde sayfadaki düğmeye tıklama onu seçiyor, Layout kutusunu gösteriyor (44 × 18) ve tıklama sayfaya ulaşmıyor; `<body>` seçilip Styles'ta `margin` 24'ten 60 piksele çevrilince sayfadaki düğme tam 36 piksel kayıyor ve yeni yerinde tıklanabiliyor; Performance son kareyi, aşamalarını ve nedenlerini gösteriyor; F12 DevTools'un kendi penceresinden kapatıyor, sayfadan yeniden açıyor; sayfanın penceresi kapanınca süreç 0 ile bitiyor. Rust'ta tıklama sayacı yok (sayfa bir dosya); yerine `--watch`: pencere açıkken kaydedilen stil dosyası düğmeyi 80 piksel kaydırıyor (M7.5'ten kalan, `pump` döngüsünün gerçek pencerede denenmesi). Hepsi aynı koşuda geçmedi: ilk toplu koşuda Python ve Go'da, ikincisinde Rust'ta imleç bir tıklamadan önce hedef pencerenin üstünde değildi ve betik başka bir şeye tıklamamak için durdu. Betik sebebi ikinci koşudan beri yazıyor: Rust'ınki farenin o sırada yer değiştirmesiydi, ilk koşudaki ikisininki bilinmiyor. Üçü de sonraki koşularında geçti |
| Bellek | `tests/hosts/memory.ps1`, artık DevTools açık halini de ölçüyor: F12 pencereye ileti olarak gönderiliyor, üç saniye DevTools'un penceresinden sayılıyor. Üç tur, özel bellek / çalışma kümesi, MB. **Kapalı**, CPU: C 10,8 / 30,2; Python 22,5 / 43,5; Go 22,0 / 31,9; Node 41,4 / 71,5; Bun 136,9 / 49,9. M6.6'nın özel bellek sayıları 10,8, 22,6, 22,2, 41,5 ve 135,3'tü: kapalı DevTools ölçülebilir bir şey eklemiyor. **Açık**, CPU: C 22,1 / 41,7; Python 32,9 / 54,6; Go 33,4 / 43,6; Node 51,8 / 82,9; Bun 149,1 / 60,9; yani **10–12 MB** özel bellek fazla. **Açık**, GPU (DX12): C 158,9 / 185,9; Python 169,8 / 198,4; Go 170,7 / 188,2; Node 191,3 / 227,1; Bun 295,3 / 205,5; yani **83–87 MB** fazla. GPU'daki fark, DX12'nin bir pencereye kattığı sabit payın (M6.6: ~64 MB) ikinci kez ödenmesi artı daha büyük bir pencere: her pencere kendi wgpu örneğini ve aygıtını açıyor (`gpu.rs`). DevTools bir geliştirme aracı olduğu için ölçüt yok |
| Açık kalan | (1) DevTools'un penceresi sayfanın GPU aygıtını paylaşmıyor; paylaşmanın 83–87 MB'ın ne kadarını geri vereceği ölçülmedi. (2) Erişilebilirlik ağacında metin düğümlerinin yeri yok (`page/access.rs`), DevTools'un sekmeleri ve seçme düğmesi de rolü olmayan `div`'ler: ekran okuyucu sekme adlarını okuyor ama onları denetim olarak tanımıyor ve basamıyor. Kabul betiği bu yüzden DevTools'ta stil sayfasının verdiği yerlere tıklıyor. (3) Performance açıkken sayfanın karesi p95'te 15–25 ms uzuyor: panel her karede yeni bir çubuk ekleyip ötekileri kaydırıyor, yani çubukların hepsini yeniden boyuyor; aynı iş parçacığında olduğu için sayfa bekliyor. Kaydedilen süreler sayfanın kendi aşamaları, panelin maliyeti onlara girmiyor. Çubukları yerinde tutan halka düzeni düşünülebilir. (4) Erk değeri değişmeyen bir stil yazımında da kare hazırlıyor; bir host'un her turda aynı değeri yazması boşa boyama demek |
