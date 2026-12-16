# Third-Party Notices

AnyGuide is licensed under the Apache License 2.0 (see [LICENSE](LICENSE) and [NOTICE](NOTICE)). The built program also contains work by others.

This file covers the parts that are not Rust code. The Rust crates are listed in [`Cargo.lock`](Cargo.lock), and their licences are checked with [`deny.toml`](deny.toml). Their licence texts are not collected here yet.

## Iced icon font

A small font with the symbols of the [Iced](https://github.com/iced-rs/iced) interface toolkit, `Iced-Icons.ttf`. It is part of the `iced_graphics` crate, which is under the MIT licence. The font itself says: "Copyright (C) 2020 by original authors @ fontello.com".

```text
Copyright 2019 Héctor Ramón, Iced contributors

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

AnyGuide includes no other fonts. Its text uses fonts that are part of Windows.

## Mozilla CA certificate list

Used to check the identity of AI servers. It comes from the `webpki-roots` crate, under the [Community Data License Agreement – Permissive – Version 2.0](https://cdla.dev/permissive-2-0/).

## SQLite

The database for saved maps. [SQLite](https://www.sqlite.org/copyright.html) is in the public domain.
