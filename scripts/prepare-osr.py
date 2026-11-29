"""Prepare registered OSR shadow/reference pairs for the offline Rust benchmark."""
from io import BytesIO
from pathlib import Path
from zipfile import ZipFile
from PIL import Image

root = Path("target/qa/osr")
for part in ("01", "02"):
    with ZipFile(root / f"Control_GT{part}.zip") as labels, ZipFile(root / f"Control_Original{part}.zip") as photos:
        for name in labels.namelist():
            if not name.lower().endswith(".jpg"):
                continue
            filename = Path(name).name
            for kind, data in (("reference", labels.read(name)), ("capture", photos.read(f"Control_Original{part}/{filename}"))):
                path = root / kind / (Path(filename).stem + ".png")
                path.parent.mkdir(exist_ok=True)
                with Image.open(BytesIO(data)) as image:
                    image.thumbnail((384, 384), Image.Resampling.LANCZOS)
                    image.convert("RGB").save(path)

