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

- [ ] p1-contract §1.2 ve §7: bağlı pencere, sahiplik, iki pencerenin
  olaylarının dağıtımı, kapanma sırası. `erk`'te `App::attach` ve bağlı
  pencerenin callback'lerinde sahibin `Context`'i.
- [ ] Ekransız: sahibin `tick`'i bağlı uygulamayı da boyuyor; bağlı
  uygulamaya tıklama yalnızca onun belgesine gidiyor.
- [ ] Pencere testi (`crates/erk/tests/window.rs`, Linux Xvfb ve Windows):
  - iki pencere açılıyor ve ikisi de ilk karesini çiziyor;
  - gerçek bir tıklama tıklanan pencerenin belgesine gidiyor;
  - bağlı pencere kapanınca sahibi sürüyor;
  - sahibi kapanınca ikisi de kapanıyor ve `run` dönüyor;
  - `pump` iki pencereyi de sürüyor.
- [ ] Bir pencereli uygulama aynı: B1–B11 ve M6.4'ün döngü ölçümü
  (boştaki CPU, tıklamadan callback'e) değişmiyor.

### M7.1: Denetim yüzeyi

- [ ] Eşleşen kurallar: `erk-style` kural ağacını kaynak konumuyla veriyor;
  `erk`'te `Context::matched_rules(node)`. Test: bir sayfada UA,
  `<style>`, bağlı sayfa ve `style` özniteliğinden gelen kurallar doğru
  sırada, geçersiz kılınanlar işaretli. Yazar kurallarında kâhin Chrome:
  referans testinin yöntemiyle (`--dump-dom` ve sayfaya eklenen betik)
  `document.styleSheets`'in kuralları `element.matches` ile süzülüyor. UA
  kuralları bu kâhinin dışında kalıyor.
- [ ] Zorlanmış durumlar: `:hover` zorlanınca hesaplanmış stil, işaretçi
  gerçekten elemanın üstündeyken olanla aynı (ekransız bir işaretçi
  hareketi, `erk_app_input`).
  DOM değişmiyor; `:hover`'ı soran seçicilerin elemanları dışında kimse
  yeniden stillenmiyor (artımlı yol, M5.3).
- [ ] Seçme kipi: açıkken tıklama sayfanın callback'ine gitmiyor, seçim
  host'a geliyor; kapanınca sayfa tıklamayı yine alıyor.
- [ ] Halkalar: kare süreleri, log, olaylar, kaynak istekleri, kirlenme
  nedenleri. Gözlemci yokken ayırma yok (sayaçlı ayırıcı); halka dolunca
  en eskisi düşüyor.
- [ ] `inspect_at` ve vurgunun M2'den kalan testleri aynı.

### M7.2: `erk-devtools` ve Elements

- [ ] `crates/erk-devtools`: gömülü arayüz, bağlı pencere, sekmeler,
  `enable` ve tuş (karar 7). `erk-shell`'de F12.
- [ ] Elements: sanallaştırılmış ağaç, öznitelikler, açma ve kapama,
  seçme kipi, seçili düğümün sayfada vurgusu. Seçim iki yönlü: ağaçta seçmek
  sayfada vurgular, sayfada seçmek ağaçta o satıra gider.
- [ ] Silinen düğüm DevTools'u düşürmüyor: ağaç bir sonraki karede
  güncelleniyor, seçili düğüm silindiyse seçim boşalıyor (`STALE_NODE`
  bir hata değil, bir durum).
- [ ] **Muhafızlar:** `erk-devtools` projeden yalnızca `erk`'e bağımlı
  (karar 1); `check-no-listening.sh` (karar 10). Proje kurallarına
  satırlarıyla.
- [ ] Altın görüntüler: Elements, `examples/m2-demo.html` üstünde.

### M7.3: Styles, Computed, Layout

- [ ] Styles: kurallar önceliğe göre, kaynağıyla; geçersiz kılınan
  bildirimin üstü çizili; `:hover` ve öteki durumların zorlanması;
  bildirimi düzenlemek, eklemek, kapatmak (karar 4). Açık soru 3'ün
  cevabı.
- [ ] Computed: hesaplanmış stil, Erk'in kullandığı longhand'ler
  (p1-contract §8.1); değeri veren kurala gitmek.
- [ ] Layout: kutu modeli (kenar boşluğu, kenarlık, dolgu, içerik)
  `node_box`'tan, sayfada vurguyla aynı renkler.
- [ ] Test: Styles'ta bir değeri değiştirmek sayfanın karesini değiştiriyor
  ve yalnızca etkilenen elemanlar yeniden stilleniyor (kirlenme
  günlüğüyle).

### M7.4: Events, Performance, Console, Resources, Accessibility

- [ ] Events: host'a giden olaylar (tür, hedef, zaman); hedefe tıklamak
  Elements'te seçiyor.
- [ ] Performance: kare başına aşama süreleri, zaman çizelgesi, bir karenin
  kirlenme nedenleri ("Düğüm 742 neden yeniden yerleşti?",
  p2-incremental).
- [ ] Console: host'un logları ve Erk'in uyarıları, düzeye göre süzme.
  JavaScript konsolu değildir (yol haritası).
- [ ] Resources: Erk'in host'tan istediği kaynaklar, türleri, durumları,
  boyutları. Ağ paneli değildir.
- [ ] Accessibility: seçili düğümün rolü, adı, değeri ve durumu,
  erişilebilirlik ağacında yeri (M5.11).

### M7.5: Hot reload

- [ ] p1-contract §6: `resource_changed(url)`. Stil sayfası artımlı yeniden
  stilleniyor, görüntü yeniden çözülüyor.
- [ ] Test: bir alana yazılmış metin, odak ve seçim, bir CSS kaynağı
  değişince duruyor; değişen sayfanın kuralları uygulanıyor; başka sayfanın
  eşleşebileceği elemanlar yeniden stillenmiyor.
- [ ] Dosya izleme yardımcısı (`erk-devtools`, yoklama) ve
  `erk-shell --watch`: CSS durum korunarak, HTML belge yeniden yüklenerek.

### M7.6: C-ABI ve bağlamalar

- [ ] `erk_devtools_enable`, `erk_devtools_toggle` ve `erk_resource_changed`
  (ABI 22). Her bağlamada düşük seviyede ve nesne katmanında; `hello.c`
  F12'yi etkinleştiriyor.
- [ ] Açık soru 1'in cevabı: kütüphanenin DevTools'la ve DevTools'suz
  boyutu, B1–B11 aynı oturumda.
- [ ] README'ler: DevTools'un nasıl açıldığı, her dilde.

### M7.7: Kabul

- [ ] B22 ve B23 (aşağıda) yayımlı.
- [ ] Bellek: DevTools kapalıyken ve açıkken, M6.6'nın yöntemiyle
  (`tests/hosts/memory.ps1`).
- [ ] Elle kabul, işletim sisteminin girdisiyle (M6.6'nın yöntemi):
  - gerçek F12 DevTools'u açıyor;
  - seçme kipinde sayfaya gerçek bir tıklama öğeyi seçiyor;
  - Styles'ta bir değer değişince sayfa değişiyor;
  - Layout ve Performance doluyor.

  Her dilde README örneğiyle.
- [ ] README ve `roadmap.md`'de M7 "Bitti".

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

- [ ] F12 ile açılan DevTools, kendi uygulamasında sayfadan bir öğe
  seçiyor (test; pencereyle elle).
- [ ] Seçilen öğenin stilini değiştiriyor ve sayfa değişiyor (test;
  pencereyle elle).
- [ ] Kutu modelini ve karenin aşama sürelerini gösteriyor (altın
  görüntü).
- [ ] DevTools'un kendisi Erk ile çiziliyor, yalnızca `erk`'in herkese açık
  API'siyle (muhafız).
- [ ] Motor hiçbir portu dinlemiyor (muhafız).
- [ ] CSS hot reload sayfanın durumunu koruyor (test).

---

## Yürütme Notları

### Plan

| Konu | Not |
|---|---|
| İnceleme raporları | Planın yazıldığı gün `docs/reviews/`'ta izlenmeyen rapor yoktu |
| Yol haritasından sapmalar | Yol haritası "önce süreç içi, ikinci pencere olarak" diyor ama bugün Erk süreç başına tek pencere açabiliyor (winit'in tek döngüsü, karar 2). İkinci pencere bu yüzden taşın ilk adımı (M7.0). Hot reload'da izleme host'un, Erk'in payı `resource_changed` (karar 5); yol haritasının satırı bu ayrımı söylemiyordu |
| p1-contract §1.2 | "Birden fazla pencere birden fazla `ErkApp` ile" cümlesi uygulamada hiç tutmadı: her `App` kendi `EventLoop`'unu kuruyor, winit ikincisini reddediyor. M6'nın pencere testleri bu yüzden her senaryoyu ayrı bir süreçte koşuyor. Cümle M7.0'da bağlı pencereyle düzeltilir |
