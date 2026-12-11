// owned-core.ps1（と owned-library.ps1）の正規表現を、そのまま写したもの（手で書き写さない。title.rs のテストが owned-core.ps1 と同じかを確かめる）
// .NET と fancy-regex で書き方の違いはない（後ろを見る (?<!...) も使える）

/// RJ 番号など（$script:CodeRe）。1 つ目の組が番号
pub const CODE: &str = r#"(?<![A-Za-z0-9])((?:RJ|VJ|BJ|RE)\d{6,8})(?![0-9])"#;

/// 続き物を見分ける印（$script:SequelMarkRe）
pub const SEQUEL_MARK: &str = r#"前編|中編|後編|完結編|上巻|中巻|下巻|第\s*[0-9一二三四五六七八九十]+\s*[章話部巻幕夜]|(?<![a-z])(?:part|vol|volume|episode|ep|chapter|season)\.?\s*\d+(?![0-9])"#;

/// 版の種類を表す語（Normalize-Title で外す）
pub const EDITION_WORDS: &str =
    r#"体験版|完全版|製品版|dl版|パッケージ版|日本語版|(?<![a-z])(?:trial|demo|english|translation|patch)(?![a-z])"#;

/// ゲームの中によくあるフォルダ（$script:GameInternalDirRe。候補にせず、中にも入らない）
pub const GAME_INTERNAL_DIR: &str = r#"^(?:www|data|save|saves|savedata|audio|bgm|se|sound|sounds|music|movie|movies|video|img|image|images|graphics|pictures|fonts?|js|css|locales|swiftshader|system|game|lib|libs|plugins?|icons?|effects|monobleedingedge|.+_data)$"#;

/// ドライブの直下にある、Windows が使う隠しフォルダ（$script:SystemDirRe。開けなくてよい）
pub const SYSTEM_DIR: &str =
    r#"^(?:System Volume Information|\$RECYCLE\.BIN|Recovery|Config\.Msi|\$WinREAgent|\$SysReset|\$Windows\.~BT|\$Windows\.~WS)$"#;

/// AS Patch Finder の TSV で、題名を読む列（ConvertFrom-ASRows の $cur.Title）
pub const AS_TITLE_COLUMN: &str = "タイトル";

/// ゲームではない exe（owned-library.ps1 の $script:NotGameExeRe。大文字小文字は区別しない）
pub const NOT_GAME_EXE: &str = r#"^(?:unins\d*|uninstall(?:er)?|setup|install(?:er)?|unitycrashhandler(?:32|64)?|crashpad_handler|notification_helper|vc_?redist.*|dxsetup|dxwebsetup|nwjc|payload|zsync|zsyncmake)\.exe$"#;
