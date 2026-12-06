# 第三方元件授權 / Third-party notices

以下是隨附在執行檔裡的第三方元件（Windows ConPTY 只在 Windows 版）。
The following third-party components are bundled in the executable (Windows ConPTY only in the Windows build).

## Windows ConPTY（`conpty.dll` 與 `OpenConsole.exe`）

- **用途 / Purpose**：Windows 內建的 ConPTY 會吃掉程式問終端機的問題（背景色、前景色等），Codex 這類程式因此無法判斷深色或淺色。Windows 版把微軟的新版 ConPTY 內嵌在 `feditor.exe` 裡，第一次開終端機時解開到 `%LOCALAPPDATA%\feditor\conpty\<版本>\` 再載入。 / The ConPTY built into Windows swallows the questions programs ask the terminal (background color, foreground color…), so programs such as Codex cannot tell a dark terminal from a light one. The Windows build embeds Microsoft's newer ConPTY in `feditor.exe` and unpacks it to `%LOCALAPPDATA%\feditor\conpty\<version>\` the first time a terminal is opened.
- **來源 / Source**：NuGet 套件 [Microsoft.Windows.Console.ConPTY](https://www.nuget.org/packages/Microsoft.Windows.Console.ConPTY) 1.25.261109001（Windows Terminal 專案 / the Windows Terminal project，<https://github.com/microsoft/terminal>）。
- **檔案位置 / Files**：`ui/assets/conpty/`。
- **授權 / License**：MIT，著作權屬於 Microsoft Corporation。 / MIT, copyright Microsoft Corporation.

```text
Copyright (c) Microsoft Corporation. All rights reserved.

MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED *AS IS*, WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## KaTeX 數學字型（KaTeX_*.ttf）

- **用途 / Purpose**：Markdown 預覽的數學式（$…$）用這些字型畫字形；字型由 RaTeX 的 atex-katex-fonts 套件內嵌在執行檔裡（所有平台）。 / The math in the Markdown preview ($…$) is drawn with these fonts, embedded in the executable by RaTeX's atex-katex-fonts crate (all platforms).
- **來源 / Source**：KaTeX 專案 / the KaTeX project，<https://github.com/KaTeX/KaTeX>；排版程式 / typesetting: [RaTeX](https://github.com/erweixin/RaTeX)（MIT）。
- **授權 / License**：SIL Open Font License 1.1（字型檔；KaTeX 本身的 MIT 授權只涵蓋軟體，不涵蓋字型）。 / SIL Open Font License 1.1 for the font files (KaTeX's own MIT license covers its software, not the fonts).

```text
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded, 
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
```
