# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.4.6", "onnx==1.22.0", "pyyaml==6.0.3"]
# ///
"""Makes the models that `recognise-text-paddleocr` and `find-layout-paddleocr` look at pictures with.

    uv run engine/text-models/make_text_models.py        to engine/text-models/files

The originals are PP-OCRv6, PP-OCRv5 and PP-DocLayoutV4 of PaddleOCR (https://github.com/PaddlePaddle/PaddleOCR, Apache License 2.0),
fetched from one state each of their pages at https://huggingface.co/PaddlePaddle and checked. What is made of them
keeps their numbers in half precision, which takes half the space, and has the letters of each model in a file beside it.
"""

import hashlib
import urllib.request
from pathlib import Path

import numpy as np
import onnx
import yaml
from onnx import TensorProto, helper, numpy_helper

# For each model its name there and the state, and the checksums of the model and of its description.
ORIGINALS = {
    "layout": (
        "PP-DocLayoutV4_onnx",
        "beb3488e0d7f3a3610d5dc9c2277de8fbdf40d1c",
        "47e158c877ba082674a00463e01a52aa84917f3ba5a2c77731688c85eb4b6e75",
        "12073ce49d0f7c96fc5ad5ebda2098267913b6b4a21fe453a9085765034ee408",
    ),
    "lines": (
        "PP-OCRv6_small_det_onnx",
        "28fe5895c24fd108c19eb3e8479f4ab385fbfc62",
        "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e",
        "193f435274bf9f0b5f71a929bbfbcf148282df7e633b34e7c373e8f44741b516",
    ),
    "latin-and-chinese": (
        "PP-OCRv6_small_rec_onnx",
        "b8f84f0b80c529de40b4fbb3544b84fa7233a513",
        "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634",
        "ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1",
    ),
    "arabic": (
        "arabic_PP-OCRv5_mobile_rec_onnx",
        "14aaedcd75825982689ecf5cd64ab33ee083215a",
        "799113ebf267fbe742deb99eb36e8d42c9ddc5291ceacf92add41b4d52a59110",
        "21368419e6c016c31db55d316d59e11c128e1913e6e6fe10287084710043d3a6",
    ),
    "cyrillic": (
        "cyrillic_PP-OCRv5_mobile_rec_onnx",
        "2cef88145434beb8afa9dd82d77d799eb1ad7b29",
        "5371ee1ddaa7983cc62d0818d99e982b6804638c85e4f960d59a574094e172e5",
        "5c76cc91fa98410178a09f498db10050d0ec1634a660053d3005ab7be581f501",
    ),
    "devanagari": (
        "devanagari_PP-OCRv5_mobile_rec_onnx",
        "251aec19e36739540d35e2cc943f6aa7503b98e5",
        "cb789212ce96c69d3e74728ae4309d179281d68cb3945d0616b67cafab41c986",
        "9bd172dd26440c8ce94d1cde5d5baea6aefdc7cf3c5c8492e0beedef656d4e54",
    ),
    "greek": (
        "el_PP-OCRv5_mobile_rec_onnx",
        "8152b89d2ee0e1d4c92decab75fe75e5e3d836b6",
        "2acf17fcaea2bc81b878e311e6263b8885f48bb03796f75f9f30ed3242bbaa6d",
        "17d85b2fe2d2f24cd4ab07bcbc33e0c126859b956ced36e281dc65e2d0c1f0bf",
    ),
    "korean": (
        "korean_PP-OCRv5_mobile_rec_onnx",
        "5c6f574b8e2230adf4287b33e736d71b9fabd28e",
        "92f0b7785e64fc9090106a241cf4c1eb97472824558272751b88a2a4476d3a08",
        "f757fa1c40e99edcf27e9cce879b93eb2a51fa46f5ef39095689b8c37dd75998",
    ),
    "tamil": (
        "ta_PP-OCRv5_mobile_rec_onnx",
        "0db89798af0d5218fad9ea7ace0557526e9077f1",
        "c6d2b682d2a0ea4cb1fccdba295976f93fd439964d16cdc666cadef531accbee",
        "88a28f5a1bb30cabe38a0985cb5e6619fa4f0c7c78e57a08274674228c5219a6",
    ),
    "telugu": (
        "te_PP-OCRv5_mobile_rec_onnx",
        "f1197c83430241c58c64b0952b3a80366d04eeba",
        "8238bfc46d4cffe720ed6706e3842802467343497428693ff2bfb4e6b3caa36b",
        "acebbe53f1831bf28ddfed75aedf58225d7aa5d09100c1d5a9140a2a53b137ce",
    ),
    "thai": (
        "th_PP-OCRv5_mobile_rec_onnx",
        "1d4adbbafb1034a2fd6618498575b81ea7b69f69",
        "27618be66018f8598ac0a526a593f9f1cebf794e7eded93428e8fb016e537f5f",
        "f6ba7fefc38ca1ff398ddafa75d67d16e0b3757c4e6c833adffee98a981766c9",
    ),
}
LICENCE = (
    "https://raw.githubusercontent.com/PaddlePaddle/PaddleOCR/5cf92330404ea5860077b488557bdce2268e980e/LICENSE",
    "3840c5c0c61c294264d2dd77b8777be6ddd90121ef4e0e64abcd22edea581d6e",
)
NOTICE = """The models in this folder are PP-OCRv6, PP-OCRv5 and PP-DocLayoutV4 (layout.onnx) of PaddleOCR
(https://github.com/PaddlePaddle/PaddleOCR), by the PaddlePaddle authors, under the Apache License 2.0, which is in
LICENSE.txt. They were changed: their numbers are kept in half precision, and the letters of each are in a file of
their own.
"""

HERE = Path(__file__).parent


def fetched(name: str, url: str, checksum: str) -> bytes:
    """The content of the file, fetched unless it is there already."""
    file = HERE / "originals" / name
    if not file.exists():
        file.parent.mkdir(exist_ok=True)
        print("fetching", name)
        with urllib.request.urlopen(url) as answer:
            file.write_bytes(answer.read())
    content = file.read_bytes()
    if hashlib.sha256(content).hexdigest() != checksum:
        raise SystemExit(f"{file} is not the file it should be; remove it and try again")
    return content


def in_halves(table: onnx.TensorProto) -> onnx.TensorProto | None:
    """The table in half precision. `None` for one that is small, holds no such numbers or too large ones."""
    if table.data_type != TensorProto.FLOAT:
        return None
    numbers = numpy_helper.to_array(table)
    if numbers.size < 1024 or np.abs(numbers).max() > np.finfo(np.float16).max:
        return None
    return numpy_helper.from_array(numbers.astype(np.float16), f"{table.name} in halves")


def with_halves(model: onnx.ModelProto) -> None:
    """Keeps the large tables of numbers in half precision. They are made whole before each use, so the model still
    calculates as before."""
    graph = model.graph
    nodes = []
    for table in graph.initializer:
        if halves := in_halves(table):
            nodes.append(helper.make_node("Cast", [halves.name], [table.name], to=TensorProto.FLOAT))
            table.CopyFrom(halves)
    for node in graph.node:
        nodes.append(node)
        # Other models have each table in a node of its own.
        if node.op_type == "Constant" and (halves := in_halves(node.attribute[0].t)):
            name = node.output[0]
            node.attribute[0].t.CopyFrom(halves)
            node.output[0] = f"{name} in halves"
            nodes[-1:] = [node, helper.make_node("Cast", [node.output[0]], [name], to=TensorProto.FLOAT)]
    nodes = [onnx.NodeProto.FromString(node.SerializeToString()) for node in nodes]
    del graph.node[:]
    graph.node.extend(nodes)
    onnx.checker.check_model(model)


def main() -> None:
    files = HERE / "files"
    files.mkdir(exist_ok=True)
    for name, (page, state, model_checksum, description_checksum) in ORIGINALS.items():
        address = f"https://huggingface.co/PaddlePaddle/{page}/resolve/{state}"
        model = onnx.load_from_string(fetched(f"{name}.onnx", f"{address}/inference.onnx", model_checksum))
        description = fetched(f"{name}.yml", f"{address}/inference.yml", description_checksum)
        with_halves(model)
        onnx.save(model, files / f"{name}.onnx")
        letters = yaml.safe_load(description).get("PostProcess", {}).get("character_dict")
        if letters:
            text = "".join(f"{letter}\n" for letter in letters)
            (files / f"{name}.txt").write_text(text, encoding="utf-8", newline="\n")
        print(f"{name} {(files / f'{name}.onnx').stat().st_size} bytes, {len(letters or [])} letters")
    (files / "LICENSE.txt").write_bytes(fetched("LICENSE", *LICENCE))
    (files / "NOTICE.txt").write_text(NOTICE, encoding="utf-8")


if __name__ == "__main__":
    main()
