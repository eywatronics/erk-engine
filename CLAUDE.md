# Erk Engine — proje kuralları

Bu dosya depoda tutulur ve `.gitignore`'a **eklenmez**: kurallar makineye değil
projeye aittir.

## Ürün

**Hedef:** modern, açık kaynaklı, Rust ile güçlendirilmiş yeni nesil bir
Sciter. Sciter'la API ya da CSS uzantısı uyumluluğu hedef değil; ölçüt web
standartları ve Chrome (karşılaştırma: p1-embedded §4).

Erk **gömülü bir HTML/CSS masaüstü UI motorudur**, tarayıcı değil: host
uygulama (önce Rust, sonra C-ABI üzerinden Python, Go ve Node.js/Bun ile
JavaScript/TypeScript) DOM'u `NodeId` ile sürer, Erk çizer ve olayları
bildirir. **Bütün dil bağlamaları C-ABI üzerinden** (`erk.h`, `erk_ffi`);
hiçbiri `erk`'in Rust API'sine doğrudan bağlanmaz. **HTML içindeki `<script>` hiçbir zaman desteklenmez**: Erk'te JS
motoru yoktur, olmayacaktır; JS/TS yalnızca Erk'i dışarıdan süren bir host
dilidir (p1-embedded §3.3). Çekirdekte dosya, ağ, süreç, ortam değişkeni ve
saat yoktur; hepsi host'tan gelir. Gerekçe: [p1-embedded.md](docs/design/p1-embedded.md).

## Commit kuralları

- Commit mesajlarının sonuna **yalnızca** şu satır eklenir:

  ```
  Co-authored-by: ismet kabatepe <>
  ```

- Commit mesajlarında, açıklamalarında veya trailer'larında **hiçbir yapay zekâ
  aracının adı geçmez.** `Co-Authored-By: Claude`, `Generated with ...` ve
  benzeri satırlar eklenmez. Bu dosyanın adı da commit mesajına yazılmaz;
  "proje kuralları" denir. CI (`guards` job'ı) PR'daki commit mesajlarını, PR
  başlığını ve açıklamasını bu iki kural için denetler
  (`.github/scripts/check-commit-messages.sh`). Squash birleştirmede GitHub'ın
  oluşturduğu mesaj PR'dan sonra yazıldığı için denetlenemez: birleştirmeden
  önce elle gözden geçirilir.
- Mesaj gövdesi *ne* yapıldığını değil, **neden** yapıldığını anlatır. Kararın
  gerekçesi ve reddedilen alternatif, koda bakılarak anlaşılamayacak tek şeydir.
- Konu satırı 72 karakteri geçmez; gövde satırları 72 karakterde sarılır.
- Conventional Commits öneki kullanılır: `feat`, `fix`, `chore`, `docs`,
  `test`, `refactor`, `perf`, `ci`. Kapsam genellikle crate ya da alt sistemdir:
  `feat(dom): ...`, `fix(layout): ...`.
- Commit mesajları İngilizce yazılır.

## Dal ve PR akışı

- `main` korumalıdır; doğrudan push yapılmaz.
- Her iş kendi dalında yapılır, PR ile birleştirilir. Dal önekleri: `feat/`,
  `fix/`, `refactor/`, `docs/`, `chore/`, ve kilometre taşı işleri için `m0/`,
  `m1/`, ...
- PR açıklamalarında da yapay zekâ aracı adı veya imzası bulunmaz.
- **Yarım kalmış bir kilometre taşının üzerine bir sonraki başlamaz.**
- **Çakışmasız PR kuralı.** PR'lar squash ile birleşir: bir dalın commit'leri
  `main`'e başka bir commit olarak girer. Açık bir PR'ın dalı üzerine kurulan
  yeni dal (yığılmış dal), o PR birleşince çakışır. Bu yüzden:
  1. Açık bir PR'ın dalına ait bir düzeltme o dala commit'lenir ve **hemen
     push edilir**; PR birleşmeden önce CI'da görünmesi gerekir.
  2. Sonraki iş mümkünse `main`'den açılır. Önceki PR'a dayanmak zorundaysa
     onun dalından açılabilir, ama o dalın PR'ı açılmadan önce:
  3. Taban PR birleşir birleşmez yığılmış dal yeni `main`'e taşınır:
     `git rebase --onto origin/main <eski taban dalın ucu> <dal>`. Yalnızca
     dalın kendi commit'leri taşınır; tabanın commit'leri `main`'de zaten
     squash olarak durur. Taşınan dalın içeriği, taşımadan önceki haliyle
     `git diff` ile karşılaştırılır; fark yalnızca bilerek eklenen olmalı.
  4. Taşınmış dal `--force-with-lease` ile gönderilir; yalnızca özellik
     dallarına, hiçbir zaman `main`'e.
  5. Yığılmış bir dalın PR'ı, tabanı birleşmeden açılmaz; açıldıysa birleşme
     sonrası 3. adım hemen uygulanır ve PR'ın çakışmasız olduğu denetlenir.

## İnceleme raporları

Her `main` birleşmesinden sonra başka bir inceleyici, birleşen işin
raporunu `docs/reviews/` altına koyar.

- **Her yeni işe başlamadan önce `docs/reviews/`'a bakılır.** Henüz depoda
  izlenmeyen (yeni) bir rapor varsa önce o okunur. Her maddesi
  değerlendirilir: geçerli olanlar o işin parçası olur, geçersiz olanlar
  gerekçesiyle ilgili planın yürütme notlarına yazılır. Ondan sonra işe
  geçilir. Rapor yoksa iş doğrudan başlar.
- Rapor dosyası, onu ele alan işin commit'ine eklenir; böylece depoda
  izlenir ve "yeni rapor" yalnızca izlenmeyen dosya demek olur.
- Commit'e dosyalar adlarıyla eklenir (`git add <yol>`), hiçbir zaman
  `git add -A` ile değil: çalışma dizininde başkasının bıraktığı bir dosya
  okunmadan commit'e girmemeli.

## Dil

| Türkçe | İngilizce |
|---|---|
| `CLAUDE.md`, `docs/design/`, `docs/plans/` | `README.md`, `ARCHITECTURE.md`, `CONTRIBUTING.md`, `docs/css-support.md` (host geliştiricileri için), kod, tanımlayıcılar, yorumlar, commit mesajları, PR'lar |

Açık kaynak bir motorun katkıcıları koda ve geçmişe İngilizce bakar; tasarım
tartışması ise bu projede Türkçe yürüyor.

## Muhafız ilkesi

İki cümle, ikisi de bağlayıcı:

1. **Bir kural CI'da zorlanmıyorsa, o kural yoktur.** Yorumda ya da dokümanda
   kalan bir mimari kural ilk aceleci PR'da delinir, ve delindiği anda üzerine
   kod yazılır.
2. **Muhafız, koruduğu şeyle aynı PR'da gelir.** Önceden gelmez: henüz var
   olmayan bir süreç sınırını koruyan kural, prototiplemeyi yavaşlatır ve
   sınırın nerede olacağını bilmeden çizer. Sonraya da kalmaz: sınırın
   kendisiyle birlikte gelmeyen muhafız hiç gelmez.

Her yeni muhafız **kasıtlı bir ihlalle** denenir; yakalandığı ve geri alınınca
geçtiği ilgili planın "Yürütme Notları"na yazılır. Tek bir ihlal yetmez: aynı
kuralı delen **eşdeğer** yollar da düşünülür (başka bir yazım, başka bir
dizin, başka bir platform, bir grup izni). M0 kabul denetimi, her biri kendi
ihlalini yakalayan muhafızlardan beşinin eşdeğer bir ihlali geçirdiğini
buldu.

Bir muhafız betiği grep'in hatasını "eşleşme yok" saymaz: yok bir yol ya da
başarısız bir `cargo tree`, adımı geçirmez, düşürür.

## Bugün geçerli mimari kurallar

| Kural | Neden | Zorlama | Devreye girdiği yer |
|---|---|---|---|
| `unsafe` yasak | Bellek güvenliği projenin var olma sebebi. İstisna yalnızca adıyla listelenmiş crate'lerde | `[workspace.lints.rust] unsafe_code = "forbid"`, her crate `lints.workspace = true`; istisnalar `unsafe_code = "deny"` ve `unsafe_op_in_unsafe_fn = "forbid"` yazmak zorunda | M0 Task 1 |
| `erk-style`'ın `unsafe` yüzeyi tam beş imza | Stylo'nun `TElement`'i beş metodu `unsafe fn` tanımlıyor; bunları uygulamak gövde güvenli olsa bile lint ihlali. Başka hiçbir `unsafe` kod yok | CI (`check-style-unsafe-surface.sh`): crate'in tamamında (src, tests) yorum dışı `unsafe` belirteci tam 5 ve beşi de `unsafe fn`; `allow`/`expect(unsafe_code)` tam 5. Gövdede güvensiz işlem `forbid` ile hata | M0 Task 3 |
| `erk-dom` içinde referans sayımı yok | Döngüsel ağaçta referans sayımı sızıntı üretir; DOM arena + `NodeId` ile çalışır | `crates/erk-dom/clippy.toml` → `disallowed-types` (`Rc`, `rc::Weak`, `Arc`, `sync::Weak`), clippy `-D warnings`; `check-dom-rc-ban.sh`: lint'i ya da onu içeren grupları susturan öznitelik yok, ve crate'e eklenen bir kanarya tipini clippy'nin gerçekten reddettiği doğrulanır (silinen `clippy.toml`'u, workspace tablosundaki `allow`'u yakalar) | M0 Task 2 |
| `erk-dom` projeden hiçbir şey import etmez | En alttaki katman; parser dışında her şey ona bağlanır, o hiçbir şeye | CI'da `cargo tree -p erk-dom --target all --all-features` kontrolü (dev-dependency'ler bilerek dışarıda: yalnızca testlere girer) | M0 Task 2 |
| Kabuk motora yalnızca `erk` üzerinden ulaşır; raster'a yalnızca düz veri gider | Belge UI iş parçacığında, raster ayrı iş parçacığında (p1-contract §1.1); aralarındaki düz veri C-ABI'nin ve gerekirse ayrı bir sürecin temeli. Paylaşılan durum (`Arc<Mutex<Dom>>`) sınırı yeniden yazıma çevirir | CI: `erk-shell` projeden yalnızca `erk`'e ve `erk-devtools`'a (o da yalnızca `erk`'e, M7.2), `erk` yalnızca `erk-renderer`'a bağımlı (`cargo tree --depth 1 --target all --all-features`). `check-renderer-surface.sh`: `erk-renderer`'ın dış yüzeyi gözden geçirilmiş listeye eşit; host'a gidenler `messages.rs`'te, raster'a gidenler (display list, tablo güncellemeleri) `list.rs`'te ve ikisi de yalnızca prelude tiplerini ve kendi tiplerini kullanır (yol yok, `Arc`/`Mutex`/`Cell`/`Box`/ödünç yok), display list tipleri başka dosyada tanımlanamaz; `erk` ve kabuk `render_html` ailesini çağırmaz | M0 Task 7, T8; M3.0, M3.3 |
| `html5ever` ve `stylo` birlikte yükseltilir | İkisi `web_atoms`/`string_cache` üzerinden aynı atom tiplerini paylaşmak zorunda; html5ever 0.40 ile Stylo 0.21 uyumsuz | `html5ever = "=0.39.0"` sabit; CI'da `web_atoms` ve `string_cache` için tek sürüm kontrolü (tüm hedefler) | M0 Task 3 |
| Çekirdek G/Ç yapmaz, ortam ve saat okumaz | Gömülü motorda G/Ç host'undur: içerik dosya sistemine ulaşamaz, çekirdek deterministik kalır | `check-core-io.sh`: `erk-dom`, `erk-style`, `erk-renderer` `src`'sinde `std::fs`/`net`/`process`/`env`, `File::`, `TcpStream`, `Command::new`, `Instant::now`, `SystemTime`, fontique'in sistem taraması ve yol yüklemesi yok (yorumlar hariç); `erk-renderer`'ın bağımlılıklarında fontique/Parley `system` özelliği yok. Sistem fontlarını host tarar (p1-contract §6.2) | Yön değişikliği (M0.5 öncesi), M1.7 |
| WPT sonuçları sessizce değişmez | Bir CSS özelliğinin gerçekten çalıştığının dış kanıtı spesifikasyon testleri; geçen bir test sessizce düşerse kimse fark etmez | CI `wpt` job'ı (`erk-wpt check`): sabit WPT commit'indeki reftest sonuçları `tests/wpt/expectations.txt`'ye eşit, iki yönde; `check-wpt-expectations.sh`: PASS'ten düşüş `# lowered:` gerekçesi ister | M1.4 |
| Her bağımlılığın lisansı gözden geçirilmiş listede | Erk kapalı uygulamaların içinde de dağıtılır: atıf dışında yükümlülük getiren (GPL ailesi) bir bağımlılık host'u bağlar. MPL-2.0 (Stylo) dosya düzeyinde kalır, OFL-1.1 gömülü fontlar içindir | CI `licenses` job'ı: `cargo deny --all-features --locked check licenses`, `deny.toml`'daki her izin gerekçeli. `check-license-config.sh`: listeyi dolanan yol (istisna, `clarify`, `private`/`ignore`, `skip`, `exclude`, hedef ya da özellik daraltması, GPL ailesinden izin) yok | M1.6 |
| `render_html` hiçbir girdide paniklemez | Gömülü motor host'unun verdiği her belgeyi çizer; bozuk bir sayfa uygulamayı düşürmemeli | `tests/robustness.rs` (sabit tohumlu üreteç, `tests/robustness/` korpusu, 5000 düzey iç içelik); CI `fuzz` job'ları: sabit nightly ile cargo-fuzz, beşer dakika, paralel: `fuzz render_html (none)` sanitizer'sız (saniyede ~67 girdi, panikler) ve `fuzz render_html (address)` AddressSanitizer'la (~9, sızıntı ve bellek hataları); çöken girdi artifact olarak saklanır ve korpusa girer (kasıtlı bir panikle doğrulandı) | M1.3, M1 |
| Host'un hiçbir çağrı dizisi motoru panikletmez, oluştur/sil belleği büyütmez | Host belgeyi her sırayla değiştirebilir: eski id'ler, kendi içine ekleme, olay sırasında silinen hedef. Bunlardan biri uygulamayı düşürmemeli; satır ekleyip silen bir uygulama da gün boyu büyümemeli | `crates/erk/tests/mutations.rs`: baytları host çağrılarına çeviren yorumlayıcı (`tests/script/`) sabit tohumla, bulunanlar `FOUND` listesinde. CI `fuzz mutations (none)` ve `fuzz mutations (address)`: aynı yorumlayıcı cargo-fuzz'la beşer dakika. `crates/erk-ffi/tests/memory.rs`: C-ABI üzerinden 10 bin satır oluştur/boya/tıkla/sil döngüsünde canlı yığın baytları (sayaçlı global ayırıcı) büyümüyor | M4.2 |
| İkili boyutu bütçenin altında | Gömülü bir motorun boyutu ürünün boyutu; bütçe ölçümden konur, gerekçesiz yükselmez | `check-size-budget.sh <ad>`: Linux yayın ikilisi (`size` job'ı) ve Python wheel'lerinin taşıdığı kütüphaneler (`wheel-linux`, `wheel-windows`) `.github/size-budget.txt`'teki kendi adlı satırlarının altında; yükseltme o satırda yeni bir `# raised:` gerekçesi ister, taban commit'i depoda olmayan denetim düşer | M1.0, M6.2 |
| B16'nın yığını bütçenin altında | Erk'in var olma sebeplerinden biri az bellek (M5.13: en kötü senaryoda Electron'un en çok yarısı); diyetin kazancı sessizce geri verilmemeli | CI `size` job'ı (`check-memory-budget.sh`): `erk`'in `memory` örneği (B16) iki sayfanın boştaki canlı yığınını ve tepesini Linux'ta ölçüyor, her biri `.github/memory-budget.txt`'teki tavanın altında; ölçülen her anahtarın bütçesi, her bütçenin ölçümü var; yükseltme o satırda yeni bir `# raised:` gerekçesi ister | M5.13 |
| CSS matrisindeki her "Supported" satırın testi var | `css-support.md` host geliştiricisine verilen söz; testsiz bir "Supported" söz değildir | CI `guards` (`check-css-support.sh`): her Supported satır var olan bir testi adlandırır | M1.0 |
| C-ABI korumadan geçer, `erk.h` güncel | Panik C'ye geçerse tanımsız davranış; UI iş parçacığı dışından gelen çağrı belgeyi bozar; elle değişen başlık ABI'den sapar | `check-ffi.sh`: `erk-ffi`'nin dışa açılan her işlevi `guard`/`guard_free`/`subscribe`'dan geçer, her `unsafe` izni (`src` ve `tests`) `// SAFETY:` gerekçeli. `erk-ffi`'nin testi `include/erk.h`'yi cbindgen ile üretip karşılaştırır; C örneği (`examples/c/hello.c`) üç işletim sisteminde, Linux'ta AddressSanitizer'la derlenip çalışır. `check-ffi-deps.sh`: `erk-ffi` projeden yalnızca `erk`'e ve `erk-devtools`'a bağımlı (normal ve derleme bağımlılıkları, her hedef ve özellik, derinlik 1; yeniden adlandırma paket adıyla görünür, yol bağımlılığı adı ne olursa olsun sayılır): hiçbir bağlama motora `erk`'in API'sinin yanından ulaşmaz | M3.5, M7.6 |
| Erk'te JS motoru yok, `<script>` hiçbir zaman çalışmaz | İçerik hiçbir zaman kod çalıştıramamalı; JS/TS Erk'i yalnızca host dili olarak dışarıdan sürer (p1-embedded §3.3) | `check-no-js-engine.sh`: `Cargo.lock` ve `fuzz/Cargo.lock`'ta bilinen JS motorları yok (kilit her özelliği, hedefi ve dev-dependency'yi çözer; yeniden adlandırma paket adıyla görünür; altı eşdeğer ihlalle denendi). Belge betiği kapalı ayrıştırılır (`documents_are_parsed_as_with_scripting_disabled`) | 2026-10-07 |
| `erk-invalidation` projeden yalnızca `erk-dom`'a bağımlı | Kirlenme çekirdeği hizmet ettiği aşamaları (stil, layout, display list) bilmemeli; onu onlar tüketir (p2-incremental §3.12) | CI `guards` (`check-invalidation-deps.sh`): normal ve derleme bağımlılıkları, her hedef ve özellik, derinlik 1'de projeden yalnızca `erk-dom`; beş eşdeğer ihlalle denendi. Crate çekirdeğin parçası: `check-core-io.sh` onu da tarar | M5.2 |
| Her kare, belgenin baştan hesabıyla aynı display list'i verir | Artımlılığın en sinsi hatası ekranda unutulmuş eski bir parça; tam yeniden hesap her artımlı yolun doğruluk kâhini (M5 planı, karar 9) | Fuzz yorumlayıcısı (`crates/erk/tests/script/`) her `tick`'ten sonra `verify_frame` ile son kareyi kâhinle, değişiklik günlüğünü belgenin gerçek farkıyla karşılaştırır: sabit tohumlu test ve `fuzz mutations` job'ları. Karenin isabet bölgelerini ya da tuval rengini değiştiren ve günlüğün kayıt yollarını silen kasıtlı ihlallerle denendi | M5.0, M5.1 |
| Kısmi kare ile tam kare piksel piksel aynı | Raster yalnızca döşeme özetleri değişen yeri yeniden çiziyor; özette unutulan bir alan ya da dar bir erişim ekranda eski piksel bırakır, kâhin bunu göremez (display list'ler aynı) | `a_frame_painted_again_only_where_it_changed_is_the_whole_frame`: metin, renk, imleç, sürüklenen kutu, saydamlık ve değeri, boyama sırası takası, dönüşüm, kırpan kap, gölge, gradyan, tuval ve kaydırma boyunca her kısmi kare aynı listenin tam çizimine eşit; `every_field_an_item_paints_with_is_in_its_digest`: her öğe türünün her alanı özette. Özetten alan çıkaran, payı daraltan, sırayı ya da grupları yok sayan kasıtlı ihlallerle denendi | M5.6 |
| Bağlamalar yalnızca C-ABI'ye bağlanır | Her dil `erk.h`'nin ve paylaşımlı kütüphanenin üstünde durur. Rust API'ye doğrudan bağlanan bir bağlama, C-ABI'nin korumalarını (iş parçacığı, panik, `destroy`) atlayan ikinci bir giriş olurdu; bağlamanın derlemesi de Rust araç zincirine bağlanırdı (p1-embedded §3.3; M6 planı, karar 2 ve 12) | `check-binding-deps.sh`: workspace'te `erk`'e normal ya da derleme bağımlılığı olan yalnızca `erk-ffi`, `erk-shell` ve `erk-devtools` (`cargo tree --invert erk`, her hedef ve özellik; ilk satır `erk` olmalı). `check-bindings-no-rust.sh`: `bindings/` altında, git'in gördüğü dosyalarda (izlenen ya da yeni ve yok sayılmayan; `node_modules`'e zorla eklenen de), crate manifesti (her harf büyüklüğünde), `.rs` ya da Rust derleyen bir arka uç (maturin, setuptools-rust, PyO3) yok; içerilen tek proje başlığı `erk.h` (cgo önsözü ve açılı ayraçlı yollar dahil). `check-binding-coverage.sh`: `erk.h`'nin her işlevi her bağlamada (Python'da `lib.erk_…`, Go'da `C.erk_…`, Node eklentisinin C'sinde yorum ve dizge dışındaki `erk_…`) çağrılıyor ya da o bağlamanın `unwrapped.txt`'inde gerekçesiyle; iki yönlü. CI bağlamayı yalnızca `erk.h`'nin ve kütüphanenin kopyalandığı yeni bir dizinde kurup sınıyor (`stage-python-binding.sh`, `stage-go-binding.sh`, `stage-node-binding.sh`; Go `erk.pc` ile). 51 kasıtlı ihlalle denendi. Node eklentisinin C'si `-Wall -Wextra -Werror` ile derleniyor, testleri Linux'ta AddressSanitizer altında koşuyor. Wheel o dizinden, paketin yalnızca standart kütüphaneyi kullanan kendi arka ucuyla yapılıyor (`build-python-wheel.sh`); Linux'ta auditwheel `manylinux_2_28` etiketini glibc sembolleriyle denetliyor ve wheel'e aşılanan bir kütüphane düşürüyor; wheel temiz bir sanal ortama kurulup testler ona karşı koşuyor. npm paketleri de o dizinden (`tools/pack.mjs`): tarball'ların içeriği sahnelenen dosyalara eşit, ana paketin isteğe bağlı bağımlılıkları her platform paketi ve aynı sürümde; tarball'lar iki yeni dizine `npm install` ve `bun add` ile, hiçbir şeyin cevap vermediği bir kayıt adresiyle kuruluyor ve testler kurulu pakete karşı koşuyor (`check-node-packages.sh`) | M6.1, M6.2, M6.3, M6.4, M6.5 |
| `erk-devtools` projeden yalnızca `erk`'e bağımlı | DevTools bir host'tur: gösterdiği her şey herhangi bir host'un `erk`'in genel API'sinden okuyabildiğidir. Motorun içine uzanan bir DevTools API'nin eksiklerini gizler ve gösterdiği şey bir host'un gösterebileceğinin kanıtı olmaktan çıkar (M7 planı, karar 1) | CI `guards` (`check-devtools-deps.sh`): normal ve derleme bağımlılıkları, her hedef ve özellik, derinlik 1'de projeden yalnızca `erk`; yeniden adlandırma paket adıyla görünür, yol bağımlılığı adı ne olursa olsun sayılır. Altı eşdeğer ihlalle denendi (başka crate, takma ad, derleme bağımlılığı, tek platform, özellik arkasında, `erk` adı taşımayan yol crate'i) | M7.2 |
| Erk hiçbir portu dinlemez, ağa çıkmaz | Gömülü motor host'un sürecinde çalışır; açılan bir port uygulamayı dışarıya açar. DevTools'un getirdiği risk tam bu: DevTools host'un penceresinde çizilir, ona ulaşmanın tek yolu o pencerenin başında olmaktır (M7 planı, karar 10) | CI `guards` (`check-no-listening.sh`): workspace'in ve fuzz hedeflerinin Rust dosyalarında (src, testler, örnekler, derleme betikleri; git'in gördüğü, yorumlar hariç) soket API'si yok (`std::net` yolda ya da `use` grubunda, soket tipleri, libc ve rustix çağrıları, WinSock, adlandırılmış boru); bağlamaların C, Go, Python ve JS/TS kaynaklarında dillerinin soket modülleri yok; iki kilit dosyasında sunucu, soket ve ağ istemcisi crate'i yok. İstisnalar gerekçeli ve denetleniyor: `tokio` yalnızca `pin-project-lite`'a bağımlıyken (wasm-bindgen-futures, yalnızca WebAssembly; `net` özelliği mio'yu getirir ve düşer), `zbus` AccessKit'in AT-SPI için D-Bus istemcisi. 27 kasıtlı ihlalle denendi | M7.2 |
| CI kilit dosyasıyla derler | Altın görüntüler ve Chrome skorları `Cargo.lock`'taki sürümlerle üretildi; kilitten sapan bir manifest CI'da sessizce yeniden çözülmemeli | clippy, build, test ve `cargo tree` adımlarında `--locked` | M0 Task 8 |

## Kural takvimi

Aşağıdakiler bugün **yok**; korudukları şey geldiğinde gelirler. Tam liste ve
zorlama yöntemi: [p0-verification.md](docs/design/p0-verification.md).

| Taş | Gelen kural |
|---|---|
| M0.5 | Sözleşmenin her kuralı hangi taşta hangi muhafızla zorlanacağını söyler (p1-contract.md) |

## unsafe ve C/C++ politikası

- `unsafe` yalnızca adıyla listelenmiş crate'lerde bulunur. Bugün liste iki
  kalem: **`erk-style`**, FFI değil ama Stylo'nun trait imzası yüzünden (beş
  `unsafe fn` imzası, gövdeleri güvenli); ve **`erk-ffi`** (M3.5), çünkü C-ABI
  C'nin verdiği ham işaretçileri okur ve `#[unsafe(no_mangle)]` ile dışa
  açar. İstisna crate'i workspace lint'ini
  devralmaz, kendi `[lints]` tablosunda `unsafe_code = "deny"` ve
  `unsafe_op_in_unsafe_fn = "forbid"` yazar ve izni öğe bazında
  `#[allow(unsafe_code)]` ile, gerekçe yorumuyla verir.
- Bugün C/C++ bağımlılığı yok (işletim sisteminin pencere ve grafik
  kütüphaneleri dışında). Yeni bir C/C++ bağımlılığı bir tasarım kararıdır ve
  `docs/design/` altına yazılır.

## Derleme önkoşulları

- Rust stable; sürüm `rust-toolchain.toml`'da sabit.
- Windows: MSVC Build Tools (C++ iş yükü).
- Python 3: Stylo'nun `build.rs`'i `properties/build.py`'yi çalıştırır. Önce
  `PYTHON3` ortam değişkenine, yoksa Windows'ta `python.exe`'ye bakar.
- LLVM/libclang **gerekmez**: Stylo'da bindgen yalnızca `gecko` özelliğinde.

## Gizlilik ve güvenlik

- **Telemetri yok, ağ yok.** Motor hiçbir ağ isteği atmaz ve varsayılan olarak
  hiçbir portu dinlemez (inspector dahil).
- **G/Ç yalnızca host'ta.** Çekirdek crate'ler (`erk-dom`, `erk-invalidation`,
  `erk-style`, `erk-renderer`) dosya, ağ, süreç, ortam değişkeni ve saat kullanmaz;
  kaynaklar host'un callback'inden, zaman host'un `now_ns`'inden gelir.
  İçerikteki `url("file:///etc/passwd")` hiçbir şey okuyamaz. Erk
  `<script>`'i hiçbir zaman çalıştırmaz; içerik kod çalıştıramaz.
- Loglara sayfa içeriği, form verisi veya kimlik bilgisi yazılmaz.

## Test disiplini

- Her değişiklik testle başlar.
- `cargo test --workspace` yeşil olmadan commit yapılmaz. **Derlenmemiş Rust
  kodu commit'lenmez.**
- Render çıktısı altın PNG veya reftest ile doğrulanır. "Gözle baktım, doğru"
  bir test değildir.
- **Bir test, koruduğu şey bozulunca kırılmalı.** Yeni ya da düzeltilen her
  test, korumak istediği hatayı bilerek üreten bir mutasyonla denenir. M0
  kabulünde boyama sırası testi, metin sarının altında kalsa da geçiyordu
  (sarının mavi kanalı zaten 0'dı).
- Bir kanal ya da iş parçacığı bekleyen test zaman aşımıyla bekler: askıda
  kalan test kırılmış test değildir.
- Planın bir varsayımı yürütmede yanlış çıkarsa, düzeltilmiş gerçek o planın
  "Yürütme Notları"na yazılır; sonraki görevler oradan okunur.

## Referans testi (Chrome karşılaştırması)

Aynı HTML hem Chrome'da hem Erk'te çizilir ve görüntüler piksel piksel
karşılaştırılır (`crates/erk-renderer/tests/chrome_reference.rs`). Altın test
Erk'in kendi çıktısıyla **tam eşitliği** korur; referans testi **Chrome'a
yakınlığı** korur. Piksel piksel aynılık hedef değil (kenar yumuşatma ve
hinting farklı); sayfa başına bir içerik skoru var, skor kayıtlı beklentiye
eşit kalır ve yalnızca yazılı gerekçeyle düşer. İçerik pikseli, tuval
renginden **herhangi bir** farkı olan piksel; eşleşme toleransı kanal başına
12 ve referans sayfalarındaki en küçük düz renk farkının (17) altında kalmak
zorunda. Bunu `the_tolerance_cannot_hide_a_missing_background` testi denetler:
her Chrome görüntüsünde 1000 pikselden fazlasını kaplayan renkler düz sayılır
ve ikisi arasındaki fark toleransın üstünde olmalı.

Piksel skoru metin ağırlıklı bir sayfada glif çizimine takılır ve yerleşim
hakkında az şey söyler. Yerleşimi iki test ölçer: her blok kutusu
(`erk_boxes_match_chrome`) ve her metin düğümünün her satırı
(`erk_text_matches_chrome`, Chrome'un `Range.getClientRects()`'iyle) Chrome'la
1 CSS pikseli içinde olmalı. Bilinen metin farkları testteki gerekçeli
listededir; liste iki yönlüdür, kaybolan bir fark da testi kırar.

- **Render'ı etkileyen her önemli değişiklikten sonra çalıştırılır:** stil,
  layout, metin, boyama, UA stil sayfası, render bağımlılıklarının
  yükseltilmesi.

  ```
  cargo test -p erk-renderer --test chrome_reference -- --nocapture
  ```

  Skor tablosu commit gövdesine ve PR açıklamasına yazılır. Test `cargo test
  --workspace` içinde CI'da da koşar; Chrome gerektirmez.
- **Skor, beklentiye iki ondalıkta tam eşit olmalı; test iki yönde de
  kırılır.** Altında: gerileme, değişiklik birleşmez. Üstünde: beklenti aynı
  commit'te yükseltilir (`tests/reference/expectations.txt`). Aksi halde bir
  iyileşme sonradan hiçbir test fark etmeden geri verilebilirdi.
- **Beklenti düşürmek gerekçe ister:** düşen satırın sonunda
  `# lowered: gerekçe` yorumu olur. CI (`guards` job'ı) beklentileri PR'ın
  tabanıyla karşılaştırır ve yorumsuz düşüşü reddeder. Gerekçe boş olamaz ve
  tabandaki satırda duran, daha önceki bir düşüşün gerekçesi olamaz. Aynı
  sayfa için ikinci bir satır reddedilir (yalnızca ilki okunurdu).
  Yeniden adlandırılan bir Chrome görüntüsü eski adının skorunu taşır.
- **Her yeni render özelliği kendi referans sayfasıyla gelir** (kenarlık,
  görüntü, float, ...), muhafız ilkesiyle aynı gerekçe.
- **Chrome görüntüleri yalnızca yeni sayfa eklenince veya Chrome
  yükseltilince yakalanır**, PR içinde ayrı bir commit'te. PR squash ile
  birleşirse bu ayrım `main`'de kaybolur; bu yüzden Chrome sürümü PR
  açıklamasına da yazılır. Komut yalnızca referansı
  olmayan sayfaları yakalar; Chrome'un sürümü `VERSION.txt`'tekinden farklıysa
  sürüm karıştırmamak için reddeder. Chrome yükseltilince tüm sayfalar
  `ERK_RECAPTURE_ALL=1` ile yeniden yakalanır. Sürüm `chrome.exe`'nin sürüm
  bilgisinden okunur; Windows'ta `chrome.exe --version` açık tarayıcıya
  devredildiği için hiç çağrılmaz.

  ```
  cargo test -p erk-renderer --test chrome_reference -- --ignored capture_chrome_references
  ```

  Bir referans sayfası değişirse Chrome görüntüsü silinip yeniden yakalanır.
  Test bunu zorlar: `chrome/pages.txt` her sayfanın yakalandığı andaki
  özetini tutar ve yakalamadan sonra değişen sayfa testi kırar.
- `tests/reference/pages/` altında yalnızca `.html` dosyaları durur; sayfası
  olmayan bir beklenti ya da Chrome görüntüsü testi kırar.
- Fark görüntüleri ve rapor `target/reference-diff/` altındadır.

## Dokümanlar

- Mimari kararlar: `docs/design/`
- Yol haritası ve uygulama planları: `docs/plans/`
- Mimari tartışma yalnızca o anki taşı bloke ediyorsa yapılır; etmiyorsa
  ilgili taşın planına açık soru olarak yazılır.
