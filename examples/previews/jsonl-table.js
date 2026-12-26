// @name JSON Lines 表格
// @extensions jsonl, ndjson
// @output table
//
// 把 JSON Lines（每行一筆 JSON）轉成表格，一筆一列，例如：
//   {"time": "12:00:01", "level": "INFO", "msg": "伺服器啟動"}
//   {"time": "12:00:05", "level": "ERROR", "msg": "連線中斷", "retry": 3}
// 欄位取所有資料的聯集，依第一次出現的順序排列；沒有那個欄位的格子留空。
// 陣列與物件顯示成 JSON 文字。不是物件或格式錯誤的行，整行放在最後的「其他內容」欄。
const LIMIT = 5001; // 預覽最多顯示 5000 列；多讀一列，預覽才知道後面還有

function preview(text, info) {
  const records = [];
  const keys = new Set();
  let hasOther = false;
  const lines = text.replace(/^\uFEFF/, "").split(/\r?\n/);
  for (let i = 0; i < lines.length && records.length < LIMIT; i++) {
    const line = lines[i].trim();
    if (!line) continue;
    let value = null;
    try {
      value = JSON.parse(line);
    } catch (e) {
      // 格式錯誤：下面當成「其他內容」
    }
    if (value !== null && typeof value === "object" && !Array.isArray(value)) {
      for (const key of Object.keys(value)) keys.add(key);
      records.push({ no: i + 1, value: value, other: "" });
    } else {
      hasOther = true;
      records.push({ no: i + 1, value: {}, other: line });
    }
  }
  const columns = [...keys];
  const rows = records.map((r) => {
    const row = [r.no, ...columns.map((k) => (Object.hasOwn(r.value, k) ? r.value[k] : ""))];
    if (hasOther) row.push(r.other);
    return row;
  });
  return { header: ["行", ...columns, ...(hasOther ? ["其他內容"] : [])], rows: rows };
}
