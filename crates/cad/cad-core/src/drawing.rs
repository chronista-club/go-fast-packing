//! 図面の名称・番号に基づく分類。PDF の読取には依存しない。

/// 分野を best-effort 推定する。判定順は **分野固有語 (図面名称) → 図面番号プレフィックス →
/// 図面種別語 (平面図等 = 意匠)**。確信が無ければ None (積算士が raw_text / ファイル名で補える)。
///
/// 「平面図 / 立面図 / 配置図」はどの分野にもある**図面種別**の語であって分野の語ではない。
/// 「E-02 構内配置 平面図」を 意匠 にしないよう、プレフィックスがあればそちらを先に信じる
/// (実測、2026-09-02)。「電気 / 機械 / 構造 / 外構」は分野固有なのでプレフィックスより先。
///
/// 生テキスト全体では特記仕様書等の本文 (鋼材種別・給排水・電気設備の記述) を拾って誤爆
/// するため、分類は図面名称に限定する (raw_text は積算士の目視用に別途 SheetEntry で返す)。
///
/// `gfp-estimate` が積算セッションの主図面分野の判定 (I4「主図面が意匠図でない」warn) に
/// 再利用するため pub。ファイル名を name として渡す使い方も想定している。
pub fn classify_discipline(name: Option<&str>, drawing_no: Option<&str>) -> Option<String> {
    let hay = name.unwrap_or("");

    // 電気を先に判定 (「電気設備」が「設備」より優先)
    if hay.contains("電気") {
        return Some("電気".into());
    }
    if hay.contains("機械")
        || hay.contains("空調")
        || hay.contains("換気")
        || hay.contains("衛生")
        || hay.contains("給排水")
        || hay.contains("給水")
        || hay.contains("排水")
    {
        return Some("機械設備".into());
    }
    // 屋根伏図・天井伏図は意匠なので generic「伏図」では判定しない。構造に固有の語のみ。
    if hay.contains("構造")
        || hay.contains("基礎伏")
        || hay.contains("梁伏")
        || hay.contains("床伏")
        || hay.contains("杭伏")
        || hay.contains("軸組")
    {
        return Some("構造".into());
    }
    if hay.contains("外構") || hay.contains("造成") || hay.contains("開発") {
        return Some("外構".into());
    }
    if hay.contains("意匠") {
        return Some("意匠".into());
    }

    // 図面番号プレフィックス (A=意匠, S=構造, E=電気, M/P=機械設備) の先頭英字で推定
    if let Some(no) = drawing_no
        && let Some(c) = no.trim().chars().find(|c| c.is_ascii_alphabetic())
    {
        match c.to_ascii_uppercase() {
            'A' => return Some("意匠".into()),
            'S' => return Some("構造".into()),
            'E' => return Some("電気".into()),
            'M' | 'P' => return Some("機械設備".into()),
            _ => {}
        }
    }

    // 図面種別語 (分野固有ではない) — プレフィックスが無いときだけ意匠と見なす
    if hay.contains("平面図")
        || hay.contains("立面図")
        || hay.contains("断面図")
        || hay.contains("展開図")
        || hay.contains("矩計")
        || hay.contains("配置図")
    {
        return Some("意匠".into());
    }
    None
}
