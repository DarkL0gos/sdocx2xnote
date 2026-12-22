# sdocx2xnote

A command-line tool that converts Samsung Notes files (`.sdocx`) to the open XNotes format (`.xnote`). You can edit the imported pen strokes, images, text, and page backgrounds in XNotes.

The converter is based on [sdocx](https://github.com/twangodev/sdocx). Pen strokes and page rulings may look slightly different in XNotes.

## Build

Install Rust 1.92 or later and Cargo. Run the following command from the repository root.

```sh
cargo build --release --locked -p sdocx2xnote
```

## Usage

Convert a note and save `Lecture notes.xnote` next to the original file.

```sh
./target/release/sdocx2xnote "Lecture notes.sdocx"
```

To export selected pages to a different file, use `--pages` and `-o`.

```sh
./target/release/sdocx2xnote "Lecture notes.sdocx" --pages 1,3-5 -o Excerpts.xnote
```
