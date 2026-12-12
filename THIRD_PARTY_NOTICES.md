# Third-party notices

## pulldown-cmark

The Rust editor uses [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) to identify Markdown source ranges. It does not use a serializer to replace the document.

The MIT License

Copyright 2015 Google Inc. All rights reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.

## VoltAgent awesome-design-md

The design guidance in `DESIGN.md` and `docs/design/` is informed by and adapts selected principles from [awesome-design-md](https://github.com/VoltAgent/awesome-design-md). [Reference decisions](docs/design/references.md) identify the Claude, Linear and Mintlify analyses used and the Cal.com/Notion comparisons. These are third-party website analyses, not official brand specifications. No brand fonts, logos or other visual assets are included.

MIT License

Copyright (c) 2026 VoltAgent

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Structured Rich-Text Kernel (`src/rich_editor/`, `src/mdast_tree.rs`)

MarkVerse's visual WYSIWYG structured document-tree kernel (`src/rich_editor/` and `src/mdast_tree.rs`) is adapted from the pure-Rust headless ProseMirror / Tiptap / TableKit engine in [Longbridge NSH (`nsh-base::rich_editor`)](https://github.com/longbridge), licensed under the Apache License, Version 2.0, which in turn implements the ProseMirror document/transform/state/tables architecture (Marijn Haverbeke, MIT License) and Tiptap StarterKit / TableKit extension conventions (ueberdosis GmbH, MIT License).

Licensed under the Apache License, Version 2.0 (the "License"); you may not use these files except in compliance with the License. You may obtain a copy of the License at <http://www.apache.org/licenses/LICENSE-2.0>. Unless required by applicable law or agreed to in writing, software distributed under the License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied. See the License for the specific language governing permissions and limitations under the License.

## STIX Two Math Font (`assets/fonts/STIXTwoMath-Regular.otf`)

MarkVerse bundles `STIXTwoMath-Regular.otf` (v2.13b171) from the [STIX Fonts project](https://github.com/stipub/stixfonts) by the STI Pub Companies for consistent cross-platform mathematical formula rendering. Licensed under the SIL Open Font License, Version 1.1; the full license text is preserved in [LICENSES/STIX-TWO-OFL-1.1.txt](LICENSES/STIX-TWO-OFL-1.1.txt).
