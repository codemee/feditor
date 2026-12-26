//! 命令列參數：`feditor [選項] [檔案[:行[:欄]]]…`。
//!
//! 只負責解析（不碰畫面、不連線），主程式與 `single_instance` 用解析的結果去做事。

use std::path::{Path, PathBuf};

/// 要開的一個檔案，以及要跳到的位置（行、欄都從 1 起算）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    pub line: Option<usize>,
    pub col: Option<usize>,
}

impl Target {
    pub fn plain(path: impl Into<PathBuf>) -> Self {
        Target {
            path: path.into(),
            line: None,
            col: None,
        }
    }
}

/// `terminal send` 要送進終端機的一項東西，依命令列上的順序送。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendItem {
    /// 文字，當成使用者打的字送進去（換行是 Enter，不會自動在最後補 Enter）；`--paste` 時用括號貼上送。
    Text(String),
    /// 按鍵，例如 `Enter`、`Ctrl+C`、`Up`（寫法見 [`crate::terminal::parse_key`]）。
    Key(String),
    /// 標準輸入的內容（最後一個換行去掉）。只在命令列解析之後、送出之前用 [`SendArgs::resolve_inputs`] 換成 `Text`。
    Stdin,
    /// 檔案的內容（最後一個換行去掉）。同上，送出之前換成 `Text`。
    File(String),
}

/// `terminal new`：要在執行中的 FEditor 開的新終端機。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewTerminal {
    /// 終端機的名稱；沒指定就用預設的「終端機 N」。
    pub name: Option<String>,
    /// 要執行的 shell（程式加參數）；沒指定就用設定裡的預設終端機。
    pub shell: Option<String>,
    /// 起始資料夾；沒指定就用這個指令執行時所在的資料夾（相對路徑也以它為準）。
    pub cwd: Option<PathBuf>,
}

/// `feditor terminal` 的子命令（send、new、name、list）要交給執行中的 FEditor 的內容。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SendArgs {
    /// 終端機的名稱；沒指定就用目前的終端機。
    pub terminal: Option<String>,
    /// `-t #編號`（或 `terminal name 編號`）：用終端機的識別編號指定（不會重名、改名也不變；`--from` 的前綴和
    /// `FEDITOR_TERMINAL` 就是這個編號）。和 `terminal` 同時給的話以編號為準。
    pub terminal_id: Option<u64>,
    pub items: Vec<SendItem>,
    /// `--paste`：文字用「括號貼上」送（程式有開括號貼上模式時，換行不會被當成 Enter）。
    pub paste: bool,
    /// `--delay 毫秒`：`--paste` 的文字和後面的按鍵（Enter）之間等多久；沒指定用預設值
    /// （[`crate::terminal::PASTE_ENTER_DELAY`]）。
    pub delay_ms: Option<u64>,
    /// `terminal new`：先開一個新終端機，內容（如果有）送進它，不看 `terminal`。
    pub new_terminal: Option<NewTerminal>,
    /// `--from`：在送出的內容最前面加上「[from 名稱 #編號] 」。名稱不在命令列上，
    /// 而是靠 FEditor 開終端機時設定的環境變數 [`FROM_ENV`] 認出自己（見 [`SendArgs::resolve_from`]）。
    pub from: bool,
    /// `--from` 認出來的、送出者所在終端機的識別編號。
    pub from_uid: Option<u64>,
    /// `terminal name 編號`：不送任何東西，只問 `terminal_id` 那個終端機現在叫什麼名字（`--from` 前綴上的 `#編號` 反查名稱）。
    pub lookup: bool,
    /// `terminal list`：不送任何東西，只問現在有哪些終端機（編號、名稱、資料夾）。
    pub list: bool,
    /// 區網：寄件端接收訊息的埠（它自己開著「允許區網訊息」才有）。放在被認證碼涵蓋的請求裡，
    /// 接收端用它在來源前綴上標出回覆要送去哪裡（見 `lan.rs`）。
    pub reply_port: Option<u16>,
}

/// FEditor 開終端機時放進環境變數的、那個終端機的識別編號；`--from` 靠它認出送出者。
pub const FROM_ENV: &str = "FEDITOR_TERMINAL";

impl SendArgs {
    /// `--from` 時用環境變數 [`FROM_ENV`] 的值決定送出者；不是從 FEditor 的終端機執行的就回傳錯誤。沒有 `--from` 什麼也不做。
    pub fn resolve_from(&mut self, value: Option<&str>) -> Result<(), String> {
        if !self.from || self.from_uid.is_some() {
            return Ok(());
        }
        self.from_uid = Some(value.and_then(|v| v.trim().parse().ok()).ok_or_else(|| {
            format!("--from 要在 FEditor 的終端機裡執行（找不到環境變數 {FROM_ENV}）")
        })?);
        Ok(())
    }

    /// 把 `Stdin`、`File` 項目換成讀到的內容（最後一個換行去掉）；讀不到、或內容是空的就回傳錯誤，
    /// 不會悄悄送出空字串。沒有這類項目就不會去讀。`stdin` 只會讀一次，`file` 依檔名各讀一次。
    pub fn resolve_inputs(
        &mut self,
        stdin: impl FnOnce() -> Result<String, String>,
        file: impl Fn(&str) -> Result<String, String>,
    ) -> Result<(), String> {
        let trim = |text: String| {
            text.strip_suffix("\r\n")
                .or_else(|| text.strip_suffix('\n'))
                .unwrap_or(&text)
                .to_owned()
        };
        let mut stdin = Some(stdin);
        let mut stdin_text: Option<String> = None;
        for item in &mut self.items {
            let (text, what) = match item {
                SendItem::Stdin => {
                    if stdin_text.is_none() {
                        stdin_text = Some(trim((stdin.take().ok_or("標準輸入只能讀一次")?)()?));
                    }
                    (
                        stdin_text.clone().unwrap_or_default(),
                        "標準輸入".to_owned(),
                    )
                }
                SendItem::File(path) => (trim(file(path)?), format!("檔案 {path}")),
                _ => continue,
            };
            if text.is_empty() {
                return Err(format!("{what}是空的，沒有東西可以送"));
            }
            *item = SendItem::Text(text);
        }
        Ok(())
    }
}

/// `feditor --open-terminal [--cwd 資料夾] [-e 程式 參數…]`：開終端機分頁，可以直接執行一個程式。
/// 已經有 FEditor 在執行就交給它，沒有就啟動（見 [`crate::single_instance::claim_run`]）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunArgs {
    /// 起始資料夾；沒指定就是這個指令所在的資料夾（送出之前用 [`RunArgs::resolve_cwd`] 換成絕對路徑）。
    pub cwd: Option<PathBuf>,
    /// 要執行的程式與參數；空的就開設定裡的預設終端機（shell）。
    pub command: Vec<String>,
}

impl RunArgs {
    /// 把起始資料夾換成絕對路徑（接手的 FEditor 所在的資料夾不一樣）；指定的資料夾不存在就回傳錯誤。
    pub fn resolve_cwd(&mut self) -> Result<(), String> {
        if let Some(dir) = &self.cwd {
            if !dir.is_dir() {
                return Err(format!("資料夾不存在：{}", dir.display()));
            }
            self.cwd = Some(std::path::absolute(dir).map_err(|e| e.to_string())?);
        } else {
            self.cwd = std::env::current_dir().ok();
        }
        Ok(())
    }
}

/// 解析後的命令列。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    /// `--open-terminal`、`-e`：開終端機分頁。
    pub run: Option<RunArgs>,
    pub send: Option<SendArgs>,
    pub help: bool,
    pub version: bool,
    /// `-n`：不交給執行中的視窗，另外開一個新視窗。
    pub new_window: bool,
    /// `-w`：等這些檔案都關閉了才結束（給 `git commit` 這類呼叫編輯器的程式用）。
    pub wait: bool,
    pub targets: Vec<Target>,
    /// `--port`：這次用哪個埠和別的 FEditor 溝通（測試時避開正式版）；沒指定就用 `FEDITOR_PORT` 或預設。
    pub port: Option<u16>,
    /// `--instance`：這次用哪個執行個體名稱和別的 FEditor 溝通（優先於 `--port`）；沒指定用 `FEDITOR_INSTANCE` 或預設。
    pub instance: Option<String>,
    /// `--host 位址[:埠]`：`terminal send|list|name` 送到區網上另一台機器的 FEditor（見 `lan`），不是本機；沒指定就是本機。
    /// 對方要先配對過（`feditor pair`），位址每次都要指定（通訊錄不記位址）。
    pub host: Option<String>,
    /// 要求某個子命令的說明（`feditor terminal send --help`）：直接是那段說明文字，印出來就結束。
    pub help_for: Option<&'static str>,
    /// `feditor skill …`：列出或印出內建的 Agent skill 就結束。
    pub skill: Option<SkillCmd>,
    /// `feditor install 種類 檔案`：把檔案裝進設定資料夾（執行中的 FEditor 會請使用者確認）。
    pub install: Option<InstallCmd>,
    /// `feditor uninstall 種類 名稱`：移除當初裝進設定資料夾的檔案（執行中的 FEditor 會請使用者確認）。
    pub uninstall: Option<UninstallCmd>,
    /// `feditor pair 位址 --code 配對碼 [--name 別名]`：和區網上另一台機器配對。
    pub pair: Option<PairCmd>,
    /// `feditor machines [list|remove|rename]`：管理配對過的機器。
    pub machines: Option<MachinesCmd>,
}

/// `feditor pair 位址 --code 配對碼 [--name 別名]`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairCmd {
    pub host: String,
    pub code: String,
    /// 這台替對方取的名稱；沒給就用對方報上的名稱。
    pub name: Option<String>,
}

/// `feditor machines …`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MachinesCmd {
    List,
    Remove(String),
    Rename(String, String),
}

/// `feditor uninstall 種類 名稱`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UninstallCmd {
    pub kind: crate::ext_install::Kind,
    /// 檔名的主檔名（`feditor install` 裝進去時用的名稱）。
    pub name: String,
}

/// `feditor install 種類 檔案 [--name 名稱]`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallCmd {
    pub kind: crate::ext_install::Kind,
    /// 要安裝的來源檔案。
    pub file: PathBuf,
    /// 安裝後的檔名（主檔名）；沒給就用來源檔案的主檔名。
    pub name: Option<String>,
}

/// `feditor skill` 要做的事。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillCmd {
    /// 列出內建的 skill（`skill show` 沒給名稱、或 `skill list`）。
    List,
    /// 印出某個 skill 的 `SKILL.md`，或它附的某個檔案（`references/macros.md` 之類）。
    Show { name: String, file: Option<String> },
}

/// `--instance` 的值：英數、`-`、`_`，1 到 32 個字元。
fn parse_instance(text: &str) -> Result<String, String> {
    let text = text.trim();
    if crate::single_instance::valid_instance(text) {
        Ok(text.to_owned())
    } else {
        Err(format!(
            "--instance 要接英數、-、_ 組成的名稱（1 到 32 個字元）：{text}"
        ))
    }
}

/// `--port` 的值：1024 到 65535 的數字。
fn parse_port(text: &str) -> Result<u16, String> {
    text.trim()
        .parse::<u16>()
        .ok()
        .filter(|&p| p >= 1024)
        .ok_or_else(|| format!("--port 要接 1024 到 65535 的數字：{text}"))
}

/// 全部的說明（`feditor --help`）。
pub const USAGE: &str = "\
用法：feditor [選項] [檔案[:行[:欄]]]…
      feditor [--open-terminal] [--cwd 資料夾] [-e 程式 [參數]…]
      feditor terminal <子命令> …
      feditor install <種類> <檔案> [--name 名稱]
      feditor uninstall <種類> <名稱>
      feditor pair <位址> --code <配對碼> [--name 別名]
      feditor machines [list|remove <名稱>|rename <舊名稱> <新名稱>]
      feditor skill list|show [名稱 [檔案]]

選項：
  -n, --new-window   開新視窗，不交給已經開著的視窗
  -w, --wait         等檔案都關閉了才結束（例如 GIT_EDITOR=\"feditor --wait\"）；
                     帶著沒存的修改關掉檔案（選了「不儲存」）時結束碼是 1，否則是 0
  --instance 名稱    執行個體名稱（英數、-、_），預設 default；要同時開兩個互不干擾的 FEditor
                     （例如測試版和正式版）時各用一個名稱，也可以用環境變數 FEDITOR_INSTANCE。
                     所有模式都適用，建議放在最前面
  --port 埠          舊的寫法，等於 --instance port-埠（1024–65535，也可以用 FEDITOR_PORT）
  -e 程式 [參數]…    開一個終端機分頁直接執行這個程式，程式結束就關掉分頁；後面的都算它的參數，
                     所以要放在最後。已經有 FEditor 就開在那個視窗，沒有就啟動
  --open-terminal    同上，但沒有 -e 時執行設定裡的預設終端機（shell）
  --cwd 資料夾       上面兩個的起始資料夾；沒寫就是這個指令所在的資料夾
  -h, --help         顯示這段說明
  -v, --version      顯示版本
  --                 之後的都當成檔名

檔名後面可以接 :行 或 :行:欄，開啟後跳到那個位置，例如 feditor src/main.rs:120:5

操作執行中的 FEditor 的終端機：
  feditor terminal send [選項] [文字]…   把文字或按鍵送進終端機
  feditor terminal new [名稱] [選項]…    開新終端機（可以順便送內容）
  feditor terminal name 編號             用編號反查終端機現在的名稱
  feditor terminal list                  列出所有終端機（編號、名稱、資料夾）
  各子命令的說明：feditor terminal send --help（new、name、list 一樣）
  要開檔名剛好是 terminal 的檔案時，寫 ./terminal 或 -- terminal。

安裝巨集、預覽外掛、語法檔、配色檔、專案命令規則（要在 FEditor 視窗裡確認）：
  feditor install macro|preview|syntax|theme|project 檔案 [--name 名稱]   詳見 feditor install --help
  feditor uninstall macro|preview|syntax|theme|project 名稱                詳見 feditor uninstall --help

給 AI 程式助理用的 skill：
  feditor skill list                     列出這個版本內建的 skill
  feditor skill show 名稱 [檔案]         印出那個 skill 的 SKILL.md（或它附的檔案）
";

/// `feditor terminal --help`：子命令一覽。
pub const TERMINAL_USAGE: &str = "\
用法：feditor terminal <子命令> [選項]…

操作執行中的 FEditor 的終端機（不會把視窗叫到前面）：
  send [選項] [文字]…   把文字或按鍵送進終端機
  new [名稱] [選項]…    開新終端機（可以順便送內容）
  name 編號             用編號反查終端機現在的名稱
  list                  列出所有終端機（編號、名稱、資料夾）

各子命令的說明：feditor terminal send --help（new、name、list 一樣）。
終端機用名稱（-t 名稱）或識別編號（-t id:7）指定；FEditor 開的每個終端機都有環境變數
FEDITOR_TERMINAL（它自己的編號）。--instance 名稱（或舊的 --port 埠）可以放在最前面或任何選項之間。
";

pub const PAIR_USAGE: &str = "\
用法：feditor pair <位址[:埠]> --code <配對碼> [--name 別名]

和區網上另一台機器的 FEditor 配對（實驗）。沒有配對過的機器不能互相送訊息。步驟：
  1. 對方：設定面板「區網」頁打開「允許區網訊息」，按「新增配對」，會顯示一組配對碼（20 個英數字，5 分鐘內有效、
     只能用一次、最多試 5 次）
  2. 這台：feditor pair 對方的位址 --code 配對碼 [--name 別名]
配對成功後雙方各自記住對方（名稱與一把只屬於這一對的金鑰），之後兩邊都可以用 feditor terminal send --host 位址
互相傳訊息。通訊錄不記位址，送的時候每次要用 --host 指定。

選項：
  --code 配對碼   對方顯示的配對碼（可以含 - 與空白、不分大小寫）
  --name 別名     這台替對方取的名稱（來源前綴與 feditor machines 用）；沒給就用對方報上的名稱
  --instance 名稱 見 feditor --help（這個指令不用）

配對時新金鑰是用配對碼遮住再傳的，網路上偷看的人看不到；但之後傳的內容沒有加密，只適合信任的網路。
例如：
  feditor pair 192.168.0.150 --code ABCDE-FGHJK-LMNPQ-RSTUV --name 辦公室
";

pub const MACHINES_USAGE: &str = "\
用法：feditor machines                       列出配對過的機器
      feditor machines list                  同上
      feditor machines remove <名稱>         移除（對方之後就不能再送訊息給這台，這台也不能送給它）
      feditor machines rename <舊名稱> <新名稱>

每行一台：名稱、識別碼、配對時間（Unix 秒）。名稱不分大小寫。直接讀寫設定資料夾裡的 lan_machines.conf，
FEditor 開著也可以用，移除會馬上生效。
";

pub const UNINSTALL_USAGE: &str = "\
用法：feditor uninstall <種類> <名稱>

移除當初用 feditor install（或自己放進設定資料夾）的巨集、預覽外掛、語法檔、配色檔、專案命令規則。
執行中的 FEditor 視窗會跳出確認對話框（顯示位置與內容），使用者按「移除」才會刪除（預設按鈕是「取消」）；這個指令會等到使用者按了才結束。
需要 FEditor 已經開著。名稱是檔名的主檔名（不含副檔名），不確定就先隨便寫一個，錯誤訊息會列出已安裝的有哪些。

種類：macro、preview、syntax、theme、project（資料夾與副檔名見 feditor install --help）

移除之後都不用重開 FEditor：巨集從面板消失；預覽外掛卸載；語法檔重新載入，開著的檔案改回原本的上色；
配色從清單消失，正在用它的主題退回預設配色；專案命令規則停用（取代內建規則的檔案移除後，內建的恢復）。

安全：只會刪設定資料夾裡那一個檔案，名稱不能帶路徑，也只刪一般的檔案。

例如：
  feditor uninstall macro 安裝測試
  feditor uninstall syntax demo
";

pub const INSTALL_USAGE: &str = "\
用法：feditor install <種類> <檔案> [--name 名稱]

把檔案裝進 FEditor 的設定資料夾。執行中的 FEditor 視窗會跳出確認對話框（顯示檔名、種類、內容），
使用者按「安裝」才會寫入；這個指令會等到使用者按了才結束。需要 FEditor 已經開著。

種類：
  macro     巨集（.js）           → 巨集資料夾，裝好立刻出現在巨集面板
  preview   預覽外掛（.js）       → previews 資料夾，裝好立刻載入（不用重開）
  syntax    語法檔（.conf）       → syntax 資料夾，裝好立刻生效（不用重開）
  theme     配色檔（.conf）       → themes 資料夾，裝好立刻出現在設定面板的配色清單（不用重開）
  project   專案命令規則（.toml） → project-commands 資料夾，裝好立刻生效（不用重開）

選項：
  --name 名稱    安裝後的檔名（不含副檔名）；沒給就用來源檔案的檔名。名稱只能用文字、數字、空白、-、_、.
  --instance 名稱  和哪個 FEditor 溝通（見 feditor --help）

安全：只會寫到上面那個固定資料夾裡的一個檔案，名稱不能帶路徑；內容會先用 FEditor 的解析器檢查，
壞掉的不安裝；已經有同名檔案時對話框會註明「覆蓋」。檔案大小上限 256 KB。

移除：feditor uninstall 種類 名稱（見 feditor uninstall --help）。

例如：
  feditor install macro wrap.js
  feditor install theme midnight.conf --name 午夜
  feditor install project go.toml
";

pub const SKILL_USAGE: &str = "\
用法：feditor skill list
      feditor skill show [名稱 [檔案]]

  list                 列出這個版本內建的 Agent skill（名稱與一句話說明）
  show                 沒給名稱時等於 list
  show 名稱            印出那個 skill 的 SKILL.md
  show 名稱 檔案       印出 skill 附的檔案，例如 feditor skill show feditor-extend references/macros.md

名稱可以省略 feditor- 前綴（terminal、extend）。

給 AI 程式助理讀：已安裝的 skill 版本比 feditor --version 舊、或根本沒裝時，執行
feditor skill show 名稱 就能拿到和這個版本相符的內容。安裝到助理：設定 → Skill 頁。
";

pub const SEND_USAGE: &str = "\
用法：feditor terminal send [選項] [文字]…

把文字或按鍵送進執行中的 FEditor 的終端機（不會把視窗叫到前面，也不改變焦點與顯示的分頁）。

選項：
  -t, --terminal 名稱   終端機的名稱（分頁上最前面那段：預設的「終端機 2」或自己取的名字；
                        預設名稱也可以只寫編號 2）。寫成 id:7 是識別編號（不會重名、
                        改名也不變），也可以寫 #7，但 # 在 PowerShell、bash 會被當成註解，要加引號
                        （-t \"#7\"）；id:7 不用。沒指定時用目前的終端機，只有一個終端機時就是它
  --text 文字           明確指定一段文字（文字以 - 開頭時用）；直接寫的文字也一樣
  -k, --key 按鍵        送一個按鍵，例如 Enter、Esc、Tab、Up、Ctrl+C、Alt+B、F5
  -e, --enter           送 Enter，等於 -k Enter
  --paste               文字用「括號貼上」送：多行文字的換行不會被當成 Enter
                        （Claude Code 這類互動程式適用；要送出再加 -e）
  --delay 毫秒          --paste 的文字和後面的按鍵（例如 Enter）之間等多久；不指定就依文字長度自動決定。
                        Codex 這類程式把貼上後馬上來的 Enter 當成換行，不會送出；
                        還是沒送出就調大，0 表示不等
  -f, --file 檔案      把檔案的內容當成文字送（最後一個換行去掉）
  --stdin               從標準輸入讀文字（最後一個換行去掉），
                        例如 Get-Content 檔案 -Raw | feditor terminal send --stdin --paste -e
  --from                在送出的內容最前面加上「[from 寄件人 #編號 to 收件者 #編號] 」（固定是英文 from／to，
                        不隨語言變），讓對方知道是誰送的、怎麼回覆，也知道自己是哪個終端機（to 那個編號）。
                        只能在 FEditor 的終端機裡用（靠環境變數 FEDITOR_TERMINAL 認出自己）
  --as 編號             明確指定寄件人（7、id:7 或 \"#7\"），同時等於 --from，不看 FEDITOR_TERMINAL。
                        回覆時用收到的訊息裡「to」那個編號，例如 --as id:5
  --instance 名稱       和其他 FEditor 溝通用的執行個體名稱（--port 埠 是舊的寫法）
  --host 位址[:埠]      送到區網上另一台機器的 FEditor（預設埠 49800）。要先用 feditor pair 配對過（沒配對的機器
                        送不出去）；位址每次都要指定。對方要在設定面板「區網」頁打開「允許區網訊息」，開著就能送進
                        它所有的終端機。只能送文字與按鍵（不能 --new）；--from 會把這個終端機的編號帶過去，對方前綴是「[from 機器@位址 #編號 to …]」；內容沒有加密，只適合信任的網路

文字、按鍵依命令列上的順序送，文字不會自動補 Enter。例如：
  feditor terminal send -t 伺服器 \"cargo run\" -e
  feditor terminal send -t 2 -k Ctrl+C
  feditor terminal send --from -t 審查 \"請看一下 src/main.rs\" --paste -e
  feditor terminal send -t id:7 \"收到\" -e
";

pub const NEW_USAGE: &str = "\
用法：feditor terminal new [名稱] [選項]…

在執行中的 FEditor 開一個新終端機，不會把視窗叫到前面，輸入焦點也留在原來的地方。
成功時印出新終端機的名稱，之後可以用 feditor terminal send -t 名稱 送東西進去。

  名稱                  終端機的名稱；沒寫就是預設的「終端機 N」。已經有同名的終端機會失敗
  -s, --shell shell     要執行的 shell（程式加參數）；沒寫用設定裡的預設終端機
  -d, --cwd 資料夾      起始資料夾；沒寫就是這個指令所在的資料夾
  --text、-k、-e、--paste、--delay、-f、--stdin、--from 的用法和 feditor terminal send 一樣：
                        開好之後依序送進去（這裡直接寫的文字是名稱，要送的文字用 --text）
  --instance 名稱       和其他 FEditor 溝通用的執行個體名稱（--port 埠 是舊的寫法）

例如：
  feditor terminal new 審查
  feditor terminal new 伺服器 -d ~/code/app --text \"cargo run\" -e
";

pub const NAME_USAGE: &str = "\
用法：feditor terminal name 編號

用編號反查終端機現在的名稱（改過名也是最新的）。編號可以寫成 7、id:7 或 #7（# 在 PowerShell、bash 要加引號），
例如收到「[from 審查 #7]」想知道 #7 是誰。找不到那個編號就失敗。
自己的名稱：feditor terminal name $FEDITOR_TERMINAL（PowerShell 是 $env:FEDITOR_TERMINAL）。
";

pub const LIST_USAGE: &str = "\
用法：feditor terminal list

列出執行中的 FEditor 裡所有的終端機，每行一個，用 Tab 分隔：#編號、名稱、目前資料夾。
編號可以用在 feditor terminal send -t id:編號。
";

/// `feditor terminal` 的子命令。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Send,
    New,
    Name,
    List,
}

impl Mode {
    fn usage(self) -> &'static str {
        match self {
            Mode::Send => SEND_USAGE,
            Mode::New => NEW_USAGE,
            Mode::Name => NAME_USAGE,
            Mode::List => LIST_USAGE,
        }
    }

    /// 錯誤訊息裡的名稱。
    fn label(self) -> &'static str {
        match self {
            Mode::Send => "terminal send",
            Mode::New => "terminal new",
            Mode::Name => "terminal name",
            Mode::List => "terminal list",
        }
    }
}

/// 解析 `args`（不含程式名稱）。不認得的選項回傳錯誤訊息。
pub fn parse(args: impl IntoIterator<Item = std::ffi::OsString>) -> Result<Args, String> {
    parse_with(args, |p| p.exists())
}

/// `text` 是 `--instance`、`--port` 或它們的 `=值` 寫法就記進 `out`（必要時從 `args` 取值），回傳有沒有處理。
fn take_port(
    text: &str,
    args: &mut impl Iterator<Item = std::ffi::OsString>,
    out: &mut Args,
) -> Result<bool, String> {
    if text == "--instance" {
        let value = args.next().ok_or("--instance 後面要接值")?;
        out.instance = Some(parse_instance(&value.to_string_lossy())?);
    } else if let Some(value) = text.strip_prefix("--instance=") {
        out.instance = Some(parse_instance(value)?);
    } else if text == "--port" {
        let value = args.next().ok_or("--port 後面要接值")?;
        out.port = Some(parse_port(&value.to_string_lossy())?);
    } else if let Some(value) = text.strip_prefix("--port=") {
        out.port = Some(parse_port(value)?);
    } else if text == "--host" {
        let value = args.next().ok_or("--host 後面要接位址")?;
        out.host = Some(value.to_string_lossy().trim().to_owned());
    } else if let Some(value) = text.strip_prefix("--host=") {
        out.host = Some(value.trim().to_owned());
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// 以前版本的 `--send` 等旗標已經移除：不認得時提示新的寫法。
fn unknown_option(text: &str) -> String {
    let hint = match text {
        "--send" => Some("terminal send"),
        "--new-terminal" => Some("terminal new"),
        "--name-of" => Some("terminal name"),
        _ => None,
    };
    match hint {
        Some(new) => {
            format!("不認得的選項：{text}（已改成 feditor {new}，見 feditor terminal --help）")
        }
        None => format!("不認得的選項：{text}"),
    }
}

fn parse_with(
    args: impl IntoIterator<Item = std::ffi::OsString>,
    exists: impl Fn(&Path) -> bool,
) -> Result<Args, String> {
    let mut out = Args::default();
    let mut only_files = false;
    let mut args = args.into_iter().peekable();
    // 最前面的 --instance 名稱、--port 埠（或 =值 的寫法）：後面接哪種模式都適用
    while let Some(arg) = args.peek() {
        let text = arg.to_string_lossy().into_owned();
        if !["--port", "--instance", "--host"]
            .iter()
            .any(|o| text.starts_with(o))
        {
            break;
        }
        args.next();
        if !take_port(&text, &mut args, &mut out)? {
            return Err(unknown_option(&text));
        }
    }
    // 第一個參數是 `terminal`：一律是子命令（和目前資料夾裡有沒有同名的檔案無關）。
    // 要開叫 terminal 的檔案，寫 ./terminal 或 -- terminal。系統（檔案總管、Finder、檔案管理員）
    // 轉交來的都是完整路徑，不會是單獨的 `terminal`。叫 send 的檔案維持是檔案。
    if args.peek().is_some_and(|a| a == "terminal") {
        args.next();
        parse_terminal(&mut args, &mut out)?;
        return Ok(out);
    }
    // `feditor uninstall …`：同樣一律是子命令（要開叫 uninstall 的檔案寫 ./uninstall）
    if args.peek().is_some_and(|a| a == "uninstall") {
        args.next();
        parse_uninstall(&mut args, &mut out)?;
        return Ok(out);
    }
    // `feditor pair …`、`feditor machines …`：同樣一律是子命令（要開同名的檔案寫 ./pair）
    if args.peek().is_some_and(|a| a == "pair") {
        args.next();
        parse_pair(&mut args, &mut out)?;
        return Ok(out);
    }
    if args.peek().is_some_and(|a| a == "machines") {
        args.next();
        parse_machines(&mut args, &mut out)?;
        return Ok(out);
    }
    // `feditor install …`：同樣一律是子命令（要開叫 install 的檔案寫 ./install）
    if args.peek().is_some_and(|a| a == "install") {
        args.next();
        parse_install(&mut args, &mut out)?;
        return Ok(out);
    }
    // `feditor skill …`：同樣一律是子命令（要開叫 skill 的檔案寫 ./skill）
    if args.peek().is_some_and(|a| a == "skill") {
        args.next();
        parse_skill(&mut args, &mut out)?;
        return Ok(out);
    }
    let mut run = RunArgs::default();
    let mut open_terminal = false;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        if !only_files && text.starts_with('-') && text.len() > 1 {
            if take_port(&text, &mut args, &mut out)? {
                continue;
            }
            match text.as_ref() {
                "--" => only_files = true,
                "-n" | "--new-window" => out.new_window = true,
                "-w" | "--wait" => out.wait = true,
                "-h" | "--help" => out.help = true,
                "-v" | "--version" => out.version = true,
                "--open-terminal" => open_terminal = true,
                "--cwd" => run.cwd = Some(args.next().ok_or("--cwd 後面要接資料夾")?.into()),
                t if t.starts_with("--cwd=") => run.cwd = Some(t["--cwd=".len()..].into()),
                // 之後全部是要執行的程式和它的參數，原樣交給它
                "-e" => {
                    for word in args.by_ref() {
                        let word = word
                            .into_string()
                            .map_err(|w| format!("-e 的參數不是有效的文字：{}", w.to_string_lossy()))?;
                        run.command.push(word);
                    }
                    if run.command.is_empty() {
                        return Err("-e 後面要接要執行的程式".to_owned());
                    }
                    open_terminal = true;
                }
                // macOS 從 Finder 啟動舊式程式時會帶這個，不是檔名
                t if t.starts_with("-psn_") => {}
                t => return Err(unknown_option(t)),
            }
            continue;
        }
        out.targets
            .push(split_position(&PathBuf::from(&arg), &exists));
    }
    if open_terminal {
        if !out.targets.is_empty() || out.wait {
            return Err("--open-terminal、-e 不能和檔案或 --wait 一起用".to_owned());
        }
        out.run = Some(run);
    } else if run.cwd.is_some() {
        return Err("--cwd 要和 --open-terminal 或 -e 一起用".to_owned());
    }
    Ok(out)
}

/// 用別的名字被叫起來時要補在最前面的參數：Debian、Ubuntu 的 `x-terminal-emulator` 指到 FEditor 時，
/// 它的意思是「開終端機」（沒有參數、或 `-e 程式`），不是開編輯器。
pub fn implied_args(argv0: Option<&std::ffi::OsStr>) -> Option<std::ffi::OsString> {
    let name = Path::new(argv0?).file_name()?;
    (name == "x-terminal-emulator").then(|| "--open-terminal".into())
}

/// `feditor uninstall` 後面：`種類 名稱`。沒有參數或 `-h`／`--help` 是顯示說明。
fn parse_uninstall(
    args: &mut impl Iterator<Item = std::ffi::OsString>,
    out: &mut Args,
) -> Result<(), String> {
    let mut positional: Vec<String> = Vec::new();
    let mut literal = false;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        if literal || !text.starts_with('-') || text == "-" {
            positional.push(text);
            continue;
        }
        if take_port(&text, args, out)? {
            continue;
        }
        match text.as_str() {
            "--" => literal = true,
            "-h" | "--help" => {
                out.help_for = Some(UNINSTALL_USAGE);
                return Ok(());
            }
            t => return Err(format!("uninstall 不認得的選項：{t}")),
        }
    }
    if positional.is_empty() {
        out.help_for = Some(UNINSTALL_USAGE);
        return Ok(());
    }
    let [kind_text, name] = positional.as_slice() else {
        return Err(if positional.len() == 1 {
            "uninstall 要接兩個參數：種類與名稱（feditor uninstall macro 名稱）".to_owned()
        } else {
            format!("uninstall 只接兩個參數（種類與名稱），多了：{}", positional[2])
        });
    };
    let kind = crate::ext_install::Kind::parse(kind_text).ok_or_else(|| {
        format!("uninstall 不認得的種類：{kind_text}（可用：macro、preview、syntax、theme、project）")
    })?;
    out.uninstall = Some(UninstallCmd {
        kind,
        name: name.clone(),
    });
    Ok(())
}

/// `feditor install` 後面：`種類 檔案 [--name 名稱]`。沒有參數或 `-h`／`--help` 是顯示說明。
/// `feditor pair` 後面：`位址 --code 配對碼 [--name 別名]`。沒有參數或 `-h`／`--help` 是顯示說明。
fn parse_pair(
    args: &mut impl Iterator<Item = std::ffi::OsString>,
    out: &mut Args,
) -> Result<(), String> {
    let mut positional: Vec<String> = Vec::new();
    let (mut code, mut name): (Option<String>, Option<String>) = (None, None);
    let mut literal = false;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        if literal || !text.starts_with('-') || text == "-" {
            positional.push(text);
            continue;
        }
        if take_port(&text, args, out)? {
            continue;
        }
        match text.as_str() {
            "--" => literal = true,
            "-h" | "--help" => {
                out.help_for = Some(PAIR_USAGE);
                return Ok(());
            }
            "--code" => {
                code = Some(args.next().ok_or("pair 的 --code 後面要接配對碼")?.to_string_lossy().into_owned());
            }
            t if t.starts_with("--code=") => code = Some(t["--code=".len()..].to_owned()),
            "--name" => {
                name = Some(args.next().ok_or("pair 的 --name 後面要接名稱")?.to_string_lossy().into_owned());
            }
            t if t.starts_with("--name=") => name = Some(t["--name=".len()..].to_owned()),
            t => return Err(format!("pair 不認得的選項：{t}")),
        }
    }
    if positional.is_empty() && code.is_none() {
        out.help_for = Some(PAIR_USAGE);
        return Ok(());
    }
    let [host] = positional.as_slice() else {
        return Err(if positional.is_empty() {
            "pair 要接對方的位址（feditor pair 192.168.0.150 --code 配對碼）".to_owned()
        } else {
            format!("pair 只接一個位址，多了：{}", positional[1])
        });
    };
    let code = code.ok_or("pair 要用 --code 給對方顯示的配對碼")?;
    out.pair = Some(PairCmd {
        host: host.clone(),
        code,
        name,
    });
    Ok(())
}

/// `feditor machines` 後面：`[list]`、`remove 名稱`、`rename 舊名稱 新名稱`。
fn parse_machines(
    args: &mut impl Iterator<Item = std::ffi::OsString>,
    out: &mut Args,
) -> Result<(), String> {
    let mut words: Vec<String> = Vec::new();
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        if text == "-h" || text == "--help" {
            out.help_for = Some(MACHINES_USAGE);
            return Ok(());
        }
        if take_port(&text, args, out)? {
            continue;
        }
        words.push(text);
    }
    out.machines = Some(match words.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] | ["list"] => MachinesCmd::List,
        ["remove", name] => MachinesCmd::Remove((*name).to_owned()),
        ["rename", old, new] => MachinesCmd::Rename((*old).to_owned(), (*new).to_owned()),
        ["remove"] | ["remove", ..] => return Err("machines remove 要接一個名稱".to_owned()),
        ["rename", ..] => return Err("machines rename 要接舊名稱與新名稱".to_owned()),
        [other, ..] => {
            return Err(format!("machines 不認得的子命令：{other}（可用：list、remove、rename）"));
        }
    });
    Ok(())
}

fn parse_install(
    args: &mut impl Iterator<Item = std::ffi::OsString>,
    out: &mut Args,
) -> Result<(), String> {
    let mut positional: Vec<std::ffi::OsString> = Vec::new();
    let mut name: Option<String> = None;
    let mut literal = false;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        if literal || !text.starts_with('-') || text == "-" {
            positional.push(arg);
            continue;
        }
        if take_port(&text, args, out)? {
            continue;
        }
        match text.as_str() {
            "--" => literal = true,
            "-h" | "--help" => {
                out.help_for = Some(INSTALL_USAGE);
                return Ok(());
            }
            "--name" => {
                let value = args.next().ok_or("install 的 --name 後面要接值")?;
                name = Some(value.to_string_lossy().into_owned());
            }
            t if t.starts_with("--name=") => name = Some(t["--name=".len()..].to_owned()),
            t => return Err(format!("install 不認得的選項：{t}")),
        }
    }
    if positional.is_empty() {
        out.help_for = Some(INSTALL_USAGE);
        return Ok(());
    }
    let [kind, file] = positional.as_slice() else {
        return Err(if positional.len() == 1 {
            "install 要接兩個參數：種類與檔案（feditor install macro 檔案.js）".to_owned()
        } else {
            format!("install 只接兩個參數（種類與檔案），多了：{}", positional[2].to_string_lossy())
        });
    };
    let kind_text = kind.to_string_lossy();
    let kind = crate::ext_install::Kind::parse(&kind_text).ok_or_else(|| {
        format!("install 不認得的種類：{kind_text}（可用：macro、preview、syntax、theme、project）")
    })?;
    out.install = Some(InstallCmd {
        kind,
        file: PathBuf::from(file),
        name,
    });
    Ok(())
}

/// `feditor skill` 後面：`list`、`show [名稱 [檔案]]`。沒有子命令或 `-h`／`--help`／`help` 是顯示說明；
/// `show` 沒給名稱就是列出清單。
fn parse_skill(
    args: &mut impl Iterator<Item = std::ffi::OsString>,
    out: &mut Args,
) -> Result<(), String> {
    let Some(sub) = args.next() else {
        out.help_for = Some(SKILL_USAGE);
        return Ok(());
    };
    let rest: Vec<String> = args.map(|a| a.to_string_lossy().into_owned()).collect();
    if rest.iter().any(|a| a == "-h" || a == "--help") {
        out.help_for = Some(SKILL_USAGE);
        return Ok(());
    }
    match sub.to_str() {
        Some("list") => {
            if let Some(extra) = rest.first() {
                return Err(format!("skill list 不接受參數：{extra}"));
            }
            out.skill = Some(SkillCmd::List);
            Ok(())
        }
        Some("show") => {
            let mut it = rest.into_iter();
            out.skill = Some(match it.next() {
                None => SkillCmd::List,
                Some(name) => SkillCmd::Show {
                    name,
                    file: it.next(),
                },
            });
            if let Some(extra) = it.next() {
                return Err(format!("skill show 最多接 skill 名稱與檔案兩個參數：{extra}"));
            }
            Ok(())
        }
        Some("-h" | "--help" | "help") => {
            out.help_for = Some(SKILL_USAGE);
            Ok(())
        }
        _ => Err(format!(
            "skill 沒有這個子命令：{}（可用：list、show；feditor skill --help 有說明）",
            sub.to_string_lossy()
        )),
    }
}

/// `feditor terminal` 後面：子命令（`send`、`new`、`name`、`list`）。沒有子命令或 `-h`／`--help`／`help` 是顯示一覽。
fn parse_terminal(
    args: &mut impl Iterator<Item = std::ffi::OsString>,
    out: &mut Args,
) -> Result<(), String> {
    let sub = loop {
        let Some(arg) = args.next() else {
            out.help_for = Some(TERMINAL_USAGE);
            return Ok(());
        };
        // `feditor terminal --port 5000 list`：子命令前面也可以給 --port
        if !take_port(&arg.to_string_lossy(), args, out)? {
            break arg;
        }
    };
    let mode = match sub.to_str() {
        Some("send") => Mode::Send,
        Some("new") => Mode::New,
        Some("name") => Mode::Name,
        Some("list") => Mode::List,
        Some("-h" | "--help" | "help") => {
            out.help_for = Some(TERMINAL_USAGE);
            return Ok(());
        }
        _ => {
            return Err(format!(
                "terminal 沒有這個子命令：{}（可用：send、new、name、list；feditor terminal --help 有說明）",
                sub.to_string_lossy()
            ));
        }
    };
    match mode {
        Mode::Send | Mode::New => {
            let send = parse_send(mode, args, out)?;
            // 要求說明（--help）時不執行任何動作
            if out.help_for.is_none() {
                out.send = Some(send);
            }
        }
        Mode::Name | Mode::List => {
            if let Some(send) = parse_lookup(mode, args, out)? {
                out.send = Some(send);
            }
        }
    }
    Ok(())
}

/// 解析 `terminal name 編號`、`terminal list`。要求說明時回傳 `None`。
fn parse_lookup(
    mode: Mode,
    args: &mut impl Iterator<Item = std::ffi::OsString>,
    out: &mut Args,
) -> Result<Option<SendArgs>, String> {
    let label = mode.label();
    let mut id: Option<String> = None;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        if take_port(&text, args, out)? {
            continue;
        }
        if text == "-h" || text == "--help" {
            out.help_for = Some(mode.usage());
            return Ok(None);
        }
        if text.starts_with('-') && text.len() > 1 {
            return Err(format!("{label} 不認得的選項：{text}"));
        }
        if mode == Mode::List {
            return Err(format!("{label} 不接參數：{text}"));
        }
        if id.replace(text.clone()).is_some() {
            return Err(format!("{label} 只接一個編號：{text}"));
        }
    }
    if mode == Mode::List {
        return Ok(Some(SendArgs {
            list: true,
            ..Default::default()
        }));
    }
    let id = id.ok_or_else(|| format!("{label} 後面要接終端機的編號"))?;
    let uid =
        parse_terminal_id(&id).ok_or_else(|| format!("{label} 要接終端機的編號（數字）：{id}"))?;
    Ok(Some(SendArgs {
        terminal_id: Some(uid),
        lookup: true,
        ..Default::default()
    }))
}

/// `id:7`（不分大小寫）或 `#7`：用識別編號指定終端機。`id:` 在各種 shell 都不用加引號，`#` 在 PowerShell、bash 會變註解。
fn terminal_id_ref(text: &str) -> Option<u64> {
    let text = text.trim();
    let rest = text.strip_prefix('#').or_else(|| {
        text.get(..3)
            .filter(|p| p.eq_ignore_ascii_case("id:"))
            .map(|_| &text[3..])
    })?;
    rest.trim().parse().ok()
}

/// 終端機的識別編號：`7`、`id:7` 或 `#7`（`terminal name` 用）。
fn parse_terminal_id(text: &str) -> Option<u64> {
    terminal_id_ref(text).or_else(|| text.trim().parse().ok())
}

/// 解析 `terminal send`（`mode` 是 `Send`）或 `terminal new`（`New`）後面的參數。
/// `new` 直接寫的文字是終端機的名稱（要送的文字用 `--text`），不能用 `-t`；
/// 它也不要求有內容，可以只開終端機。
fn parse_send(
    mode: Mode,
    args: &mut impl Iterator<Item = std::ffi::OsString>,
    out: &mut Args,
) -> Result<SendArgs, String> {
    let new_mode = mode == Mode::New;
    let label = mode.label();
    let mut send = SendArgs::default();
    let mut new = new_mode.then(NewTerminal::default);
    let mut literal = false; // `--` 之後都是文字（或名稱）
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        if literal || !text.starts_with('-') || text == "-" {
            match new.as_mut() {
                Some(n) if n.name.is_some() => {
                    return Err(format!(
                        "{label} 只能有一個名稱（要送的文字請用 --text）：{text}"
                    ));
                }
                Some(n) => n.name = Some(text),
                None => send.items.push(SendItem::Text(text)),
            }
            continue;
        }
        if take_port(&text, args, out)? {
            continue;
        }
        let mut value = |name: &str| {
            args.next()
                .map(|v| v.to_string_lossy().into_owned())
                .ok_or_else(|| format!("{name} 後面要接值"))
        };
        match text.as_str() {
            "--" => literal = true,
            "-h" | "--help" => {
                out.help_for = Some(mode.usage());
                return Ok(SendArgs::default());
            }
            "-t" | "--terminal" if new_mode => {
                return Err("terminal new 不能用 -t：名稱直接寫在後面".to_owned());
            }
            // `-t id:7`、`-t #7` 是識別編號，其他是名稱
            "-t" | "--terminal" => {
                let wanted = value(&text)?;
                match terminal_id_ref(&wanted) {
                    Some(uid) => send.terminal_id = Some(uid),
                    None => send.terminal = Some(wanted),
                }
            }
            "-s" | "--shell" if new_mode => {
                let shell = value(&text)?;
                new.as_mut().expect("new_mode").shell = Some(shell);
            }
            "-d" | "--cwd" if new_mode => {
                let dir = value(&text)?;
                new.as_mut().expect("new_mode").cwd = Some(PathBuf::from(dir));
            }
            "--from" => send.from = true,
            // `--as id:5`：明確指定寄件人（回覆時用訊息裡「to」那個編號），不看 FEDITOR_TERMINAL
            "--as" => {
                let who = value(&text)?;
                send.from_uid = Some(parse_terminal_id(&who).ok_or_else(|| {
                    format!("--as 後面要接終端機編號（7、id:7 或 \"#7\"），不是 {who}")
                })?);
                send.from = true;
            }
            "--text" => send.items.push(SendItem::Text(value(&text)?)),
            "-k" | "--key" => {
                let key = value(&text)?;
                crate::terminal::parse_key(&key)?;
                send.items.push(SendItem::Key(key));
            }
            "-e" | "--enter" => send.items.push(SendItem::Key("Enter".to_owned())),
            "--paste" => send.paste = true,
            "--delay" => {
                let ms = value(&text)?;
                send.delay_ms = Some(ms.parse::<u64>().map_err(|_| {
                    format!("--delay 後面要接毫秒數（0 以上的整數），不是 {ms}")
                })?);
            }
            "--stdin" => send.items.push(SendItem::Stdin),
            "-f" | "--file" => send.items.push(SendItem::File(value(&text)?)),
            t => {
                return Err(format!(
                    "{label} 不認得的選項：{t}（文字以 - 開頭時請用 --text）"
                ));
            }
        }
    }
    if new.is_none() && send.items.is_empty() {
        return Err(format!("{label} 要至少給一段文字、一個按鍵或 --stdin"));
    }
    send.new_terminal = new;
    Ok(send)
}

/// 單一個參數／路徑字串拆成檔案與位置（用實際的檔案系統判斷檔案存不存在）。
/// macOS 會把命令列裡的路徑再用 Apple Event 送一次給程式，那條路也要走這裡。
pub fn parse_target(path: &Path) -> Target {
    split_position(path, &|p: &Path| p.exists())
}

/// 把 `檔案:行:欄` 拆開。整段本身就是存在的檔案（檔名真的有冒號）時不拆；
/// 拆掉之後的檔案不存在也照拆（FEditor 不允許檔名有冒號，當成要建立的新檔案）。
fn split_position(path: &Path, exists: &impl Fn(&Path) -> bool) -> Target {
    let whole = Target::plain(path);
    let Some(text) = path.to_str() else {
        return whole;
    };
    if exists(path) {
        return whole;
    }
    let mut rest = text;
    let mut numbers: Vec<usize> = Vec::new();
    while numbers.len() < 2 {
        let Some((head, tail)) = rest.rsplit_once(':') else {
            break;
        };
        match tail.parse::<usize>() {
            Ok(n) if !head.is_empty() => {
                numbers.push(n);
                rest = head;
            }
            _ => break,
        }
    }
    // 單一字母開頭的（Windows 的磁碟機代號，例如 `C:5`）不是檔名加位置
    if numbers.is_empty() || rest.chars().count() < 2 {
        return whole;
    }
    numbers.reverse();
    Target {
        path: PathBuf::from(rest),
        line: numbers.first().copied().filter(|&n| n > 0),
        col: numbers.get(1).copied().filter(|&n| n > 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_to_run_takes_everything_after_e_and_does_not_mix_with_files() {
        let parse = |args: &[&str]| run(args, &[]);
        let program = |cwd: Option<&str>, command: &[&str]| {
            Some(RunArgs {
                cwd: cwd.map(PathBuf::from),
                command: command.iter().map(|w| (*w).to_owned()).collect(),
            })
        };
        assert_eq!(parse(&["--open-terminal"]).unwrap().run, program(None, &[]));
        // xdg-terminal-exec、KDE：`.desktop` 的 Exec 後面接 --cwd= 與 -e；程式自己的選項不能被我們吃掉
        assert_eq!(
            parse(&["--open-terminal", "--cwd=/a b", "-e", "vim", "-n", "--", "x y", "-e"])
                .unwrap()
                .run,
            program(Some("/a b"), &["vim", "-n", "--", "x y", "-e"])
        );
        let args = parse(&["--instance", "t", "--cwd", "/x", "-n", "-e", "terminal"]).unwrap();
        assert_eq!(args.run, program(Some("/x"), &["terminal"]));
        assert!(args.new_window && args.instance.as_deref() == Some("t"));
        for bad in [
            &["-e"][..],
            &["--cwd", "/x"],
            &["--open-terminal", "--cwd"],
            &["a.txt", "-e", "vim"],
            &["--open-terminal", "a.txt"],
            &["--wait", "-e", "vim"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        // `--` 之後是檔名
        assert_eq!(parse(&["--", "-e"]).unwrap().targets.len(), 1);
        let implied = |name: &str| implied_args(Some(std::ffi::OsStr::new(name)));
        assert!(implied("/usr/bin/x-terminal-emulator").is_some());
        assert!(implied("/opt/feditor").is_none() && implied_args(None).is_none());
    }

    fn run(args: &[&str], existing: &[&str]) -> Result<Args, String> {
        parse_with(args.iter().map(std::ffi::OsString::from), |p| {
            existing.iter().any(|e| Path::new(e) == p)
        })
    }

    #[test]
    fn plain_paths_and_flags() {
        let a = run(&["-n", "--wait", "a.txt", "b.txt"], &[]).unwrap();
        assert!(a.new_window && a.wait && !a.help && !a.version);
        assert_eq!(
            a.targets,
            vec![Target::plain("a.txt"), Target::plain("b.txt")]
        );
        assert!(run(&["-h"], &[]).unwrap().help);
        assert!(run(&["--version"], &[]).unwrap().version);
    }

    #[test]
    fn send_parses_terminal_text_and_keys_in_order() {
        let a = run(
            &[
                "terminal",
                "send",
                "-t",
                "伺服器",
                "cargo run",
                "-e",
                "--text",
                "-x",
                "-k",
                "Ctrl+C",
            ],
            &[],
        )
        .unwrap();
        let send = a.send.unwrap();
        assert_eq!(send.terminal.as_deref(), Some("伺服器"));
        assert_eq!(
            send.items,
            vec![
                SendItem::Text("cargo run".into()),
                SendItem::Key("Enter".into()),
                SendItem::Text("-x".into()),
                SendItem::Key("Ctrl+C".into()),
            ]
        );
        assert!(a.targets.is_empty());
        // `--` 之後都是文字
        let send = run(&["terminal", "send", "--", "-k"], &[])
            .unwrap()
            .send
            .unwrap();
        assert_eq!(send.items, vec![SendItem::Text("-k".into())]);
    }

    #[test]
    fn send_rejects_bad_input_and_only_the_first_argument_makes_it_a_send() {
        assert!(run(&["terminal", "send"], &[]).is_err(), "沒有內容");
        assert!(
            run(&["terminal", "send", "-k", "Nonsense"], &[]).is_err(),
            "不認得的按鍵"
        );
        assert!(run(&["terminal", "send", "-t"], &[]).is_err(), "缺值");
        assert!(run(&["terminal", "send", "--bogus", "x"], &[]).is_err());
        // 單獨的 send 只是檔名
        let a = run(&["send"], &[]).unwrap();
        assert!(a.send.is_none() && a.targets == vec![Target::plain("send")]);
    }

    #[test]
    fn terminal_is_a_subcommand_only_as_the_first_word_and_never_depends_on_files() {
        // 不管資料夾裡有沒有叫 terminal 的檔案，第一個字就是子命令
        for existing in [&[][..], &["terminal"], &["terminal", "send"]] {
            let a = run(&["terminal", "list"], existing).unwrap();
            assert!(a.send.is_some_and(|s| s.list) && a.targets.is_empty());
        }
        // 要開叫 terminal 的檔案：加路徑，或用 --
        let a = run(&["./terminal"], &["./terminal"]).unwrap();
        assert!(a.send.is_none() && a.targets == vec![Target::plain("./terminal")]);
        let a = run(&["--", "terminal"], &[]).unwrap();
        assert!(a.send.is_none() && a.targets == vec![Target::plain("terminal")]);
        // 系統（檔案總管、Finder、檔案管理員）傳來的是完整路徑
        for path in [r"C:\x\terminal", "/Users/me/terminal", r"C:\Apps\send"] {
            let a = run(&[path], &[]).unwrap();
            assert!(
                a.send.is_none() && a.targets == vec![Target::plain(path)],
                "{path}"
            );
        }
        // 不是第一個字：只是另一個檔名
        let a = run(&["a.txt", "terminal", "list"], &[]).unwrap();
        assert!(a.send.is_none());
        assert_eq!(a.targets.len(), 3);
        // --port 在前面不影響
        let a = run(&["--port", "50000", "terminal", "list"], &[]).unwrap();
        assert!(a.send.is_some_and(|s| s.list) && a.port == Some(50000));
    }

    #[test]
    fn the_old_flags_are_gone_and_the_error_points_to_the_new_form() {
        for (old, new) in [
            ("--send", "terminal send"),
            ("--new-terminal", "terminal new"),
            ("--name-of", "terminal name"),
        ] {
            let e = run(&[old, "x"], &[]).unwrap_err();
            assert!(e.contains(old) && e.contains(new), "{e}");
        }
        assert!(
            !run(&["--nope"], &[]).unwrap_err().contains("已改成"),
            "別的選項不亂提示"
        );
    }

    #[test]
    fn subcommand_help_and_unknown_subcommands() {
        let a = run(&["terminal"], &[]).unwrap();
        assert_eq!(a.help_for, Some(TERMINAL_USAGE));
        assert_eq!(
            run(&["terminal", "--help"], &[]).unwrap().help_for,
            Some(TERMINAL_USAGE)
        );
        assert_eq!(
            run(&["terminal", "help"], &[]).unwrap().help_for,
            Some(TERMINAL_USAGE)
        );
        for (sub, usage) in [
            ("send", SEND_USAGE),
            ("new", NEW_USAGE),
            ("name", NAME_USAGE),
            ("list", LIST_USAGE),
        ] {
            let a = run(&["terminal", sub, "--help"], &[]).unwrap();
            assert_eq!(a.help_for, Some(usage), "{sub}");
            assert!(a.send.is_none() && a.targets.is_empty());
            assert_eq!(
                run(&["terminal", sub, "-h"], &[]).unwrap().help_for,
                Some(usage)
            );
        }
        let e = run(&["terminal", "bogus"], &[]).unwrap_err();
        assert!(
            e.starts_with("terminal ") && e.contains("send、new、name、list"),
            "{e}"
        );
        // 一般的 -h 還是顯示全部
        let a = run(&["-h"], &[]).unwrap();
        assert!(a.help && a.help_for.is_none());
    }

    #[test]
    fn list_takes_no_arguments() {
        let send = run(&["terminal", "list"], &[]).unwrap().send.unwrap();
        assert!(send.list && !send.lookup && send.items.is_empty());
        assert!(run(&["terminal", "list", "x"], &[]).is_err());
        assert!(run(&["terminal", "list", "--bogus"], &[]).is_err());
    }

    #[test]
    fn paste_stdin_and_file_options_are_resolved_before_sending() {
        let send = run(
            &[
                "terminal",
                "send",
                "--paste",
                "--stdin",
                "-e",
                "--file",
                "提示.txt",
            ],
            &[],
        )
        .unwrap()
        .send
        .unwrap();
        assert!(send.paste);
        assert_eq!(
            send.items,
            vec![
                SendItem::Stdin,
                SendItem::Key("Enter".into()),
                SendItem::File("提示.txt".into())
            ]
        );
        // 只有 --stdin 或 --file 也算有內容
        assert!(
            run(&["terminal", "send", "--stdin"], &[]).is_ok()
                && run(&["terminal", "send", "-f", "x"], &[]).is_ok()
        );
        assert!(run(&["terminal", "send", "--file"], &[]).is_err(), "缺檔名");
        // --delay：毫秒數，沒給就是 None（用預設值）；不是整數或缺值都要報錯
        let delay = |args: &[&str]| run(args, &[]).map(|p| p.send.unwrap().delay_ms);
        assert_eq!(delay(&["terminal", "send", "x", "-e"]), Ok(None));
        assert_eq!(
            delay(&["terminal", "send", "--paste", "--delay", "350", "x", "-e"]),
            Ok(Some(350))
        );
        assert_eq!(delay(&["terminal", "send", "--delay", "0", "x"]), Ok(Some(0)));
        assert!(delay(&["terminal", "send", "--delay", "abc", "x"]).is_err());
        assert!(delay(&["terminal", "send", "--delay", "-5", "x"]).is_err());
        assert!(delay(&["terminal", "send", "x", "--delay"]).is_err());
        let no_file = |_: &str| -> Result<String, String> { panic!("不該讀檔") };
        let mut send = send;
        send.resolve_inputs(
            || Ok("a\nb\n".to_owned()),
            |p| Ok(format!("內容來自{p}\r\n")),
        )
        .unwrap();
        assert_eq!(
            send.items[0],
            SendItem::Text("a\nb".into()),
            "最後一個換行去掉"
        );
        assert_eq!(
            send.items[2],
            SendItem::Text("內容來自提示.txt".into()),
            "檔案內容也去掉最後一個換行"
        );
        let mut crlf = SendArgs {
            items: vec![SendItem::Stdin],
            ..Default::default()
        };
        crlf.resolve_inputs(|| Ok("x\r\n\r\n".to_owned()), no_file)
            .unwrap();
        assert_eq!(
            crlf.items[0],
            SendItem::Text("x\r\n".into()),
            "只去掉最後一個"
        );
        let mut none = SendArgs {
            items: vec![SendItem::Text("t".into())],
            ..Default::default()
        };
        none.resolve_inputs(|| panic!("沒有 --stdin 不該去讀"), no_file)
            .unwrap();
        // 讀不到、或內容是空的：回報錯誤，不會悄悄送出空字串（PowerShell 的管線不會傳給視窗程式，讀到的就是空的）
        let mut bad = SendArgs {
            items: vec![SendItem::Stdin],
            ..Default::default()
        };
        assert!(
            bad.resolve_inputs(|| Err("讀不到".into()), no_file)
                .is_err()
        );
        let mut empty = SendArgs {
            items: vec![SendItem::Stdin],
            ..Default::default()
        };
        assert!(
            empty
                .resolve_inputs(|| Ok(String::new()), no_file)
                .unwrap_err()
                .contains("標準輸入是空的")
        );
        let mut empty_file = SendArgs {
            items: vec![SendItem::File("a".into())],
            ..Default::default()
        };
        assert!(
            empty_file
                .resolve_inputs(|| Ok("x".into()), |_| Ok("\n".into()))
                .unwrap_err()
                .contains("檔案 a是空的")
        );
    }
    #[test]
    fn new_terminal_takes_a_name_shell_and_folder_and_may_carry_content() {
        let a = run(&["terminal", "new"], &[]).unwrap();
        let send = a.send.unwrap();
        assert_eq!(send.new_terminal, Some(NewTerminal::default()));
        assert!(
            send.items.is_empty() && a.targets.is_empty(),
            "可以只開終端機"
        );
        let send = run(
            &[
                "terminal",
                "new",
                "伺服器",
                "-s",
                "pwsh -NoLogo",
                "--cwd",
                "src",
                "--text",
                "cargo run",
                "-e",
                "--from",
            ],
            &[],
        )
        .unwrap()
        .send
        .unwrap();
        assert_eq!(
            send.new_terminal,
            Some(NewTerminal {
                name: Some("伺服器".into()),
                shell: Some("pwsh -NoLogo".into()),
                cwd: Some(PathBuf::from("src")),
            })
        );
        assert_eq!(
            send.items,
            vec![
                SendItem::Text("cargo run".into()),
                SendItem::Key("Enter".into())
            ]
        );
        assert!(send.from && send.terminal.is_none());
        // 名稱只能一個；-t 不能用；--shell／--cwd 只屬於 terminal new
        assert!(run(&["terminal", "new", "a", "b"], &[]).is_err());
        assert!(run(&["terminal", "new", "-t", "a"], &[]).is_err());
        assert!(run(&["terminal", "send", "-s", "x", "文字"], &[]).is_err());
        assert!(run(&["terminal", "send", "--cwd", "x", "文字"], &[]).is_err());
        assert!(run(&["terminal", "new", "-s"], &[]).is_err(), "缺值");
        // `--` 之後的是名稱，可以用 - 開頭
        let send = run(&["terminal", "new", "--", "-x"], &[])
            .unwrap()
            .send
            .unwrap();
        assert_eq!(send.new_terminal.unwrap().name.as_deref(), Some("-x"));
    }

    #[test]
    fn host_works_in_the_terminal_subcommands_in_any_position_and_secret_is_gone() {
        let a = run(&["terminal", "send", "--host", "192.168.1.20:50000", "-t", "x", "hi"], &[]).unwrap();
        assert_eq!(a.host.as_deref(), Some("192.168.1.20:50000"));
        assert_eq!(a.send.unwrap().terminal.as_deref(), Some("x"));
        let a = run(&["--host=pc2", "terminal", "list"], &[]).unwrap();
        assert_eq!(a.host.as_deref(), Some("pc2"));
        assert!(a.send.unwrap().list);
        // 沒指定就是本機
        assert_eq!(run(&["terminal", "list"], &[]).unwrap().host, None);
        // 缺值；金鑰已經拿掉（改用配對）
        assert!(run(&["terminal", "list", "--host"], &[]).is_err());
        assert!(run(&["terminal", "list", "--secret", "K"], &[]).is_err());
    }

    #[test]
    fn pair_takes_an_address_a_code_and_an_optional_name() {
        let a = run(&["pair", "192.168.0.150", "--code", "AB-CD", "--name", "辦公室"], &[]).unwrap();
        assert_eq!(
            a.pair,
            Some(PairCmd { host: "192.168.0.150".into(), code: "AB-CD".into(), name: Some("辦公室".into()) })
        );
        let a = run(&["pair", "--code=X", "pc:50123"], &[]).unwrap();
        assert_eq!(a.pair, Some(PairCmd { host: "pc:50123".into(), code: "X".into(), name: None }));
        assert_eq!(run(&["pair"], &[]).unwrap().help_for, Some(PAIR_USAGE));
        assert_eq!(run(&["pair", "-h"], &[]).unwrap().help_for, Some(PAIR_USAGE));
        assert!(run(&["pair", "192.168.0.150"], &[]).unwrap_err().contains("--code"));
        assert!(run(&["pair", "--code", "X"], &[]).unwrap_err().contains("位址"));
        assert!(run(&["pair", "a", "b", "--code", "X"], &[]).unwrap_err().contains("多了"));
        assert!(run(&["pair", "a", "--code"], &[]).is_err());
        assert!(run(&["pair", "a", "--bogus"], &[]).is_err());
    }

    #[test]
    fn machines_lists_removes_and_renames() {
        let cmd = |words: &[&str]| {
            let mut v = vec!["machines"];
            v.extend_from_slice(words);
            run(&v, &[]).map(|a| a.machines)
        };
        assert_eq!(cmd(&[]), Ok(Some(MachinesCmd::List)));
        assert_eq!(cmd(&["list"]), Ok(Some(MachinesCmd::List)));
        assert_eq!(cmd(&["remove", "pc"]), Ok(Some(MachinesCmd::Remove("pc".into()))));
        assert_eq!(cmd(&["rename", "a", "b"]), Ok(Some(MachinesCmd::Rename("a".into(), "b".into()))));
        assert!(cmd(&["remove"]).is_err() && cmd(&["rename", "a"]).is_err() && cmd(&["bogus"]).is_err());
        assert_eq!(run(&["machines", "--help"], &[]).unwrap().help_for, Some(MACHINES_USAGE));
    }

    #[test]
    fn instance_works_in_every_mode_and_must_be_a_valid_name() {
        assert_eq!(run(&["a.txt"], &[]).unwrap().instance, None);
        let a = run(&["--instance", "dev", "a.txt"], &[]).unwrap();
        assert_eq!((a.instance.as_deref(), a.targets.len()), (Some("dev"), 1));
        assert_eq!(
            run(&["--instance=dev-2", "-n"], &[]).unwrap().instance.as_deref(),
            Some("dev-2")
        );
        let a = run(&["--instance", "dev", "terminal", "send", "hi"], &[]).unwrap();
        assert_eq!(a.instance.as_deref(), Some("dev"));
        assert_eq!(a.send.unwrap().items, vec![SendItem::Text("hi".into())]);
        assert_eq!(
            run(&["terminal", "list", "--instance", "x_1"], &[])
                .unwrap()
                .instance
                .as_deref(),
            Some("x_1")
        );
        // 名稱會變成檔名的一部分：路徑分隔、空白、空字串、太長都不行；缺值也不行
        for bad in [
            &["--instance", "../x"][..],
            &["--instance", "a b"],
            &["--instance", ""],
            &["--instance"],
            &["--instance="],
            &["terminal", "send", "--instance", "a/b", "hi"],
        ] {
            assert!(run(bad, &[]).is_err(), "{bad:?}");
        }
        let long = "x".repeat(33);
        assert!(run(&["--instance", &long], &[]).is_err());
    }

    #[test]
    fn port_works_in_every_mode_and_must_be_a_valid_number() {
        assert_eq!(run(&["a.txt"], &[]).unwrap().port, None);
        // 開檔：最前面、檔名之間都可以；--port=埠 也可以
        let a = run(&["--port", "50000", "a.txt"], &[]).unwrap();
        assert_eq!((a.port, a.targets.len()), (Some(50000), 1));
        assert_eq!(
            run(&["a.txt", "--port", "50001"], &[]).unwrap().port,
            Some(50001)
        );
        assert_eq!(run(&["--port=50002", "-n"], &[]).unwrap().port, Some(50002));
        // 各種模式：放在最前面，或 terminal 子命令的選項之間
        let a = run(&["--port", "50003", "terminal", "send", "hi"], &[]).unwrap();
        assert_eq!(a.port, Some(50003));
        assert_eq!(a.send.unwrap().items, vec![SendItem::Text("hi".into())]);
        assert_eq!(
            run(&["terminal", "send", "--port", "50004", "hi"], &[])
                .unwrap()
                .port,
            Some(50004)
        );
        assert_eq!(
            run(&["terminal", "new", "--port=50005", "名稱"], &[])
                .unwrap()
                .port,
            Some(50005)
        );
        let a = run(&["--port", "50006", "terminal", "name", "#3"], &[]).unwrap();
        assert_eq!(
            (a.port, a.send.unwrap().terminal_id),
            (Some(50006), Some(3))
        );
        // 值不合法或缺值
        for bad in [
            &["--port", "80"][..],
            &["--port", "abc"],
            &["--port", "70000"],
            &["--port"],
            &["--port="],
            &["terminal", "send", "--port", "x", "hi"],
        ] {
            assert!(run(bad, &[]).is_err(), "{bad:?}");
        }
        // `--` 之後的 --port 是檔名
        let a = run(&["--", "--port"], &[]).unwrap();
        assert_eq!((a.port, a.targets), (None, vec![Target::plain("--port")]));
    }

    #[test]
    fn t_with_a_hash_is_a_terminal_id_and_anything_else_is_a_name() {
        let send = run(&["terminal", "send", "-t", "#7", "hi"], &[])
            .unwrap()
            .send
            .unwrap();
        assert_eq!((send.terminal_id, send.terminal), (Some(7), None));
        let send = run(&["terminal", "send", "--terminal", " #12 ", "-e"], &[])
            .unwrap()
            .send
            .unwrap();
        assert_eq!(send.terminal_id, Some(12));
        // 數字（沒有 #）仍是預設名稱的編號；# 後面不是數字就當名稱
        let send = run(&["terminal", "send", "-t", "2", "hi"], &[])
            .unwrap()
            .send
            .unwrap();
        assert_eq!(
            (send.terminal_id, send.terminal.as_deref()),
            (None, Some("2"))
        );
        let send = run(&["terminal", "send", "-t", "#審查", "hi"], &[])
            .unwrap()
            .send
            .unwrap();
        assert_eq!(
            (send.terminal_id, send.terminal.as_deref()),
            (None, Some("#審查"))
        );
        // id:7 是不用引號的寫法（各種 shell 都沒有特殊字元），不分大小寫，和 #7 一樣
        for wanted in ["id:7", "ID:7", "Id:7", " id:7 "] {
            let send = run(&["terminal", "send", "-t", wanted, "hi"], &[])
                .unwrap()
                .send
                .unwrap();
            assert_eq!(
                (send.terminal_id, send.terminal),
                (Some(7), None),
                "{wanted:?}"
            );
        }
        // id: 後面不是數字、或沒有數字：當名稱；id 沒有冒號也是名稱
        for name in ["id:abc", "id:", "id7", "idx:7", "#"] {
            let send = run(&["terminal", "send", "-t", name, "hi"], &[])
                .unwrap()
                .send
                .unwrap();
            assert_eq!(
                (send.terminal_id, send.terminal.as_deref()),
                (None, Some(name)),
                "{name}"
            );
        }
        // 不是 ASCII 的前三個字元不會讓切字串出錯
        let send = run(&["terminal", "send", "-t", "終端機:7", "hi"], &[])
            .unwrap()
            .send
            .unwrap();
        assert_eq!(send.terminal.as_deref(), Some("終端機:7"));
        // -i 已經移除
        assert!(run(&["terminal", "send", "-i", "7", "hi"], &[]).is_err());
    }

    #[test]
    fn terminal_name_takes_exactly_one_terminal_number() {
        let send = run(&["terminal", "name", "7"], &[]).unwrap().send.unwrap();
        assert!(send.lookup && send.terminal_id == Some(7) && send.items.is_empty());
        assert!(!send.from, "不需要在 FEditor 的終端機裡");
        for form in ["id:12", "ID:12", "#12", "12"] {
            let send = run(&["terminal", "name", form], &[]).unwrap().send.unwrap();
            assert_eq!(send.terminal_id, Some(12), "{form}");
        }
        let send = run(&["terminal", "name", "#12"], &[])
            .unwrap()
            .send
            .unwrap();
        assert_eq!(send.terminal_id, Some(12), "# 可以省略也可以寫");
        assert!(run(&["terminal", "name"], &[]).is_err(), "缺編號");
        assert!(run(&["terminal", "name", "abc"], &[]).is_err(), "不是數字");
        assert!(
            run(&["terminal", "name", "1", "2"], &[]).is_err(),
            "只能一個"
        );
    }

    #[test]
    fn from_needs_the_terminal_environment_variable() {
        let mut send = run(&["terminal", "send", "--from", "hi"], &[])
            .unwrap()
            .send
            .unwrap();
        assert!(send.from && send.from_uid.is_none());
        assert!(send.resolve_from(None).unwrap_err().contains(FROM_ENV));
        assert!(send.resolve_from(Some("abc")).is_err(), "不是數字");
        send.resolve_from(Some(" 42 ")).unwrap();
        assert_eq!(send.from_uid, Some(42));
        // 沒有 --from：不看環境變數
        let mut plain = run(&["terminal", "send", "hi"], &[]).unwrap().send.unwrap();
        plain.resolve_from(None).unwrap();
        assert_eq!(plain.from_uid, None);
    }

    #[test]
    fn skill_is_a_subcommand_with_list_and_show_and_everything_else_is_help_or_an_error() {
        let skill = |args: &[&str]| run(args, &[]).map(|a| a.skill);
        // 沒給名稱：列出清單
        assert_eq!(skill(&["skill", "show"]), Ok(Some(SkillCmd::List)));
        assert_eq!(skill(&["skill", "list"]), Ok(Some(SkillCmd::List)));
        assert_eq!(
            skill(&["--instance", "t", "skill", "show"]),
            Ok(Some(SkillCmd::List))
        );
        // 給名稱：印那個 skill，可以再指定附的檔案
        assert_eq!(
            skill(&["skill", "show", "extend"]),
            Ok(Some(SkillCmd::Show { name: "extend".into(), file: None }))
        );
        assert_eq!(
            skill(&["skill", "show", "feditor-extend", "references/macros.md"]),
            Ok(Some(SkillCmd::Show {
                name: "feditor-extend".into(),
                file: Some("references/macros.md".into())
            }))
        );
        // 說明
        assert_eq!(run(&["skill"], &[]).unwrap().help_for, Some(SKILL_USAGE));
        assert_eq!(run(&["skill", "--help"], &[]).unwrap().help_for, Some(SKILL_USAGE));
        let help = run(&["skill", "show", "-h"], &[]).unwrap();
        assert!(help.skill.is_none() && help.help_for == Some(SKILL_USAGE));
        let help = run(&["skill", "show", "extend", "--help"], &[]).unwrap();
        assert!(help.skill.is_none() && help.help_for == Some(SKILL_USAGE));
        // 錯誤：不認得的子命令、多餘的參數
        assert!(run(&["skill", "nope"], &[]).is_err());
        assert!(run(&["skill", "list", "x"], &[]).is_err());
        assert!(run(&["skill", "show", "a", "b", "c"], &[]).is_err());
        // 叫 skill 的檔案要寫 ./skill；其他參數照常當檔名
        assert!(run(&["./skill"], &["./skill"]).unwrap().skill.is_none());
    }

    #[test]
    fn install_takes_a_kind_a_file_and_an_optional_name() {
        use crate::ext_install::Kind;
        let install = |args: &[&str]| run(args, &[]).map(|a| a.install);
        assert_eq!(
            install(&["install", "macro", "wrap.js"]),
            Ok(Some(InstallCmd { kind: Kind::Macro, file: "wrap.js".into(), name: None }))
        );
        // 種類不分大小寫；--name 可以放前面、後面，也可以寫 =
        for args in [
            &["install", "THEME", "a.conf", "--name", "午夜"][..],
            &["install", "--name", "午夜", "theme", "a.conf"],
            &["install", "theme", "a.conf", "--name=午夜"],
            &["--instance", "t", "install", "theme", "a.conf", "--name", "午夜"],
        ] {
            assert_eq!(
                install(args),
                Ok(Some(InstallCmd { kind: Kind::Theme, file: "a.conf".into(), name: Some("午夜".into()) })),
                "{args:?}"
            );
        }
        for (word, kind) in [("preview", Kind::Preview), ("syntax", Kind::Syntax), ("project", Kind::Project)] {
            assert_eq!(install(&["install", word, "x"]).unwrap().unwrap().kind, kind);
        }
        // `--` 之後是檔名（檔名可以以 - 開頭）
        assert_eq!(
            install(&["install", "macro", "--", "-x.js"]).unwrap().unwrap().file,
            PathBuf::from("-x.js")
        );
        // 沒有參數、-h：說明
        assert_eq!(run(&["install"], &[]).unwrap().help_for, Some(INSTALL_USAGE));
        for h in [&["install", "-h"][..], &["install", "macro", "--help"]] {
            let a = run(h, &[]).unwrap();
            assert!(a.install.is_none() && a.help_for == Some(INSTALL_USAGE), "{h:?}");
        }
        // 錯誤：缺檔案、不認得的種類、多的參數、不認得的選項、--name 缺值
        for bad in [
            &["install", "macro"][..],
            &["install", "macros", "a.js"],
            &["install", "macro", "a.js", "b.js"],
            &["install", "macro", "a.js", "--bogus"],
            &["install", "macro", "a.js", "--name"],
        ] {
            let e = run(bad, &[]).unwrap_err();
            assert!(e.starts_with("install"), "{bad:?}: {e}");
        }
        // 叫 install 的檔案要寫 ./install
        assert!(run(&["./install"], &["./install"]).unwrap().install.is_none());
    }
    #[test]
    fn uninstall_takes_a_kind_and_a_name() {
        use crate::ext_install::Kind;
        let un = |args: &[&str]| run(args, &[]).map(|a| a.uninstall);
        assert_eq!(
            un(&["uninstall", "macro", "安裝測試"]),
            Ok(Some(UninstallCmd { kind: Kind::Macro, name: "安裝測試".into() }))
        );
        assert_eq!(un(&["--instance", "t", "uninstall", "SYNTAX", "demo"]).unwrap().unwrap().kind, Kind::Syntax);
        assert_eq!(un(&["uninstall", "theme", "--", "-x"]).unwrap().unwrap().name, "-x");
        assert_eq!(run(&["uninstall"], &[]).unwrap().help_for, Some(UNINSTALL_USAGE));
        let a = run(&["uninstall", "macro", "-h"], &[]).unwrap();
        assert!(a.uninstall.is_none() && a.help_for == Some(UNINSTALL_USAGE));
        for bad in [&["uninstall", "macro"][..], &["uninstall", "macros", "a"], &["uninstall", "macro", "a", "b"], &["uninstall", "macro", "a", "--bogus"]] {
            let e = run(bad, &[]).unwrap_err();
            assert!(e.starts_with("uninstall"), "{bad:?}: {e}");
        }
        assert!(run(&["./uninstall"], &["./uninstall"]).unwrap().uninstall.is_none());
        // install 與 uninstall 互不影響
        assert!(run(&["install", "macro", "a.js"], &[]).unwrap().uninstall.is_none());
    }

    #[test]
    fn as_names_the_sender_explicitly_and_wins_over_the_environment() {
        let parse = |id: &str| run(&["terminal", "send", "--as", id, "hi"], &[]).map(|p| p.send.unwrap());
        for id in ["5", "id:5", "#5"] {
            let mut send = parse(id).unwrap();
            assert!(send.from, "--as 就是 --from");
            assert_eq!(send.from_uid, Some(5));
            // 環境變數是舊的也不理它
            send.resolve_from(Some("2")).unwrap();
            assert_eq!(send.from_uid, Some(5));
        }
        assert!(parse("abc").is_err());
        assert!(run(&["terminal", "send", "hi", "--as"], &[]).is_err());
    }

    #[test]
    fn unknown_options_are_errors_but_double_dash_allows_dashed_names() {
        assert!(run(&["--nope"], &[]).is_err());
        assert_eq!(
            run(&["--", "-n"], &[]).unwrap().targets,
            vec![Target::plain("-n")]
        );
        assert_eq!(run(&["-"], &[]).unwrap().targets, vec![Target::plain("-")]);
        assert!(run(&["-psn_0_12345", "a"], &[]).unwrap().targets.len() == 1);
    }

    #[test]
    fn line_and_column_suffixes_are_split_unless_the_whole_name_exists() {
        let ex = ["src/main.rs"];
        let t = &run(&["src/main.rs:120:5"], &ex).unwrap().targets[0];
        assert_eq!(
            (t.path.as_path(), t.line, t.col),
            (Path::new("src/main.rs"), Some(120), Some(5))
        );
        let t = &run(&["src/main.rs:7"], &ex).unwrap().targets[0];
        assert_eq!((t.line, t.col), (Some(7), None));
        // 拆掉之後的檔案不存在：照拆，當成要建立的新檔案
        let t = &run(&["new.txt:3"], &ex).unwrap().targets[0];
        assert_eq!((t.path.as_path(), t.line), (Path::new("new.txt"), Some(3)));
        // 磁碟機代號不是檔名
        assert_eq!(run(&["C:5"], &ex).unwrap().targets[0], Target::plain("C:5"));
        // 檔名本身就有冒號而且存在：不拆
        assert_eq!(
            run(&["a:1"], &["a:1", "a"]).unwrap().targets[0],
            Target::plain("a:1")
        );
        // 行號 0 當作沒指定；非數字不拆
        assert_eq!(run(&["src/main.rs:0"], &ex).unwrap().targets[0].line, None);
        assert_eq!(
            run(&["src/main.rs:x"], &ex).unwrap().targets[0],
            Target::plain("src/main.rs:x")
        );
    }
}
