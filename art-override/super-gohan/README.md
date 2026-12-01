# 賽魯篇的超級賽亞人2 悟飯：戰鬥圖

這個資料夾在 repo 裡只放這份說明，不放圖；圖放在打包來源，規則見下。

## 換圖

換圖只要**覆蓋同名檔、新增缺的檔名**，不必改程式：

- 檔名＝HD 美術包裡那張圖的名字加 `.png`，例如 `battle-gohan-000.png`、`battle-gohan-909.png`、
  `gallery-party-gohan-u102-002.png`。資料夾裡有哪些檔，就換哪些格；沒有檔的格子照原本的樣子畫。
- 尺寸＝HD 美術包同名原圖四邊各加 20 px（寬、高各加 40）。例：原圖 `battle-gohan-000` 112×116，這裡的圖是 152×156。
  尺寸不對、讀不到、名字不是美術包裡的圖，遊戲不用那張圖，並在 log 寫原因。
- 顏色用圖本身的顏色（不會被重新上色）。

## 什麼時候畫

裝了 HD 美術包、而且隊伍裡有超級賽亞人2 悟飯（隊員紀錄 `+01` 是 unit `3F`）時才畫；一般悟飯（`09`）與其他角色照原樣。
沒裝 HD 美術包時不畫。遊戲把悟飯藏起來的格（例如魔閃光結尾的紫色閃屏：sprite 還在、但主畫面關掉 OBJ 層）也不畫，與包內原圖一樣。說明見 `docs/mods/art.md` 的「Super Saiyan 2 Gohan's own pictures」一節，程式是
`crates/ssd-hd/src/pack.rs` 的 `SUPER_GOHAN_DIR`。

遊戲讀的是資料目錄（`save\`）的 `art-override\super-gohan\`。這個資料夾在 repo 裡不放圖；發行用的圖放在打包來源（不進 git）的
`art-override/super-gohan/`，`launcher/fetch_assets.sh` 再把那裡的 PNG 複製進 `launcher/assets/` 嵌進啟動器；玩家執行啟動器時寫進
`save\art-override\super-gohan\`。啟動器只新增或更新、從不刪除寫過的圖，所以出過貨的圖收不回。

## 發行版帶哪些圖

打包來源的 `art-override/super-gohan/` 裡有哪些 PNG，發行版就帶哪些；`fetch_assets.sh` 只複製 PNG，同資料夾的其他檔（例如說明檔）不會被帶進啟動器。
出處與授權寫在啟動器寫進 `save\art-override\` 的 `LICENSE-ART.txt`。目前帶的圖：

超級賽亞人2 悟飯（預覽）的 47 張戰鬥圖：15 張是本專案賽魯篇的美術，經作者授權隨本專案以非商業方式散布；16 張由 AI 生成，以上游 HD 美術包的原圖為姿勢依據、以前述美術為角色依據，程式只做去背與縮放；其餘 16 張由這 31 張裁切或翻轉而成，用在角色只露出一部分或上下顛倒的畫面。
