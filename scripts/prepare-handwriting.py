"""Télécharge les fichiers vérifiés du complément manuscrit."""

import hashlib
import shutil
from pathlib import Path
from urllib.request import urlopen


SOURCE = (
    "https://huggingface.co/storytracer/squiddleocr/resolve/"
    "0e05fbe9d0a2df35871ccbe881c0c3d1380fcdd5/models/squiddle_PP-OCRv6_small_rec/"
)
FILES = {
    "inference.onnx": ("handwriting-rec.onnx", "4b6c9e60afefe9f1ec7db596d14e2a8ed39b48ad10730e335be339b7260d337e"),
    "dict.txt": ("handwriting-dictionary.txt", "0b7c71199be609f1ceedb20d0e2bc136ad8f2a0beee4bb80e6903b444b0560f9"),
    "LICENSE": ("handwriting-LICENSE.txt", "a8ad31b1c3f40dca5a84119351b8fa8ddc868edd77fad8a8ebf6d8f2d16fa4ae"),
    "NOTICE": ("handwriting-NOTICE.txt", "daa4e8e842dbf2257581b83a16065b28bc95977382bf2acd713591cc818afd14"),
    "MODEL_CARD.md": ("handwriting-MODEL_CARD.md", "b54d8f2f2834c1e3d0e3e4f57785f4827abd418f29ed856f069c52544f570b03"),
}


def digest(path: Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def main() -> None:
    directory = Path(__file__).resolve().parents[1] / "assets" / "ocr"
    directory.mkdir(parents=True, exist_ok=True)
    for upstream, (filename, expected) in FILES.items():
        destination = directory / filename
        if destination.is_file() and digest(destination) == expected:
            continue
        temporary = destination.with_suffix(destination.suffix + ".download")
        try:
            with urlopen(SOURCE + upstream, timeout=60) as response, temporary.open("wb") as output:
                shutil.copyfileobj(response, output)
            if digest(temporary) != expected:
                raise ValueError(f"Empreinte SHA-256 incorrecte pour {filename}")
            temporary.replace(destination)
        finally:
            temporary.unlink(missing_ok=True)
    print("Complément OCR manuscrit vérifié.")


if __name__ == "__main__":
    main()
