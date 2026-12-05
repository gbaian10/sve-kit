"""Train aligned and independent-proxy students on the same augmented official card images."""

from __future__ import annotations

import argparse
import math
import time
from pathlib import Path
from typing import TYPE_CHECKING

import cv2
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from sve_scan import gallery, paths

if TYPE_CHECKING:
    from sve_scan.rec_train import Embedder


def card_batch(images: np.ndarray) -> torch.Tensor:
    return torch.from_numpy(np.ascontiguousarray(images)).to("cuda").permute(0, 3, 1, 2).float().div_(255)


@torch.no_grad()
def initialize_projection(teacher: Embedder, student: Embedder, images: np.ndarray) -> torch.Tensor:
    from sve_scan.rec_train import to_input, train_idx

    student.eval()
    chosen = np.random.default_rng(707).choice(len(train_idx), min(8192, len(train_idx)), replace=False)
    fit_rows = np.zeros(len(train_idx), dtype=bool)
    fit_rows[chosen] = True
    prototypes, features = [], []
    for start in range(0, len(train_idx), 48):
        batch = to_input(card_batch(images[train_idx[start : start + 48]]))
        selected = fit_rows[start : start + len(batch)]
        with torch.autocast("cuda", dtype=torch.bfloat16):
            prototypes.append(teacher(batch))
            if selected.any():
                features.append(student.backbone(batch[torch.from_numpy(selected).to("cuda")]).float())

    centres, feature_rows = torch.cat(prototypes), torch.cat(features)
    target = centres[torch.from_numpy(fit_rows).to("cuda")]
    feature_mean, target_mean = feature_rows.mean(0), target.mean(0)
    # Ridge regression starts both projections in the teacher's space before the objectives diverge.
    centered = feature_rows - feature_mean
    gram = centered.T @ centered
    regularized = gram + torch.eye(gram.shape[0], device="cuda") * (0.002 * gram.diag().mean())
    weights = torch.linalg.solve(regularized, centered.T @ (target - target_mean))
    student.head.weight.copy_(weights.T)
    student.head.bias.copy_(target_mean - feature_mean @ weights)
    return centres


def soft_targets(ids: np.ndarray) -> tuple[torch.Tensor, torch.Tensor]:
    from sve_scan.rec_train import cls_of, same_card, sib_key, train_idx

    targets = torch.zeros((len(ids), len(train_idx)), dtype=torch.float32)
    for row, gallery_id in enumerate(ids):
        siblings = same_card[sib_key[gallery_id]]
        if len(siblings) > 1:
            targets[row, siblings] = 0.2 / (len(siblings) - 1)
        targets[row, cls_of[gallery_id]] = 0.8 if len(siblings) > 1 else 1
    classes = torch.from_numpy(cls_of[ids]).to("cuda")
    return targets.to("cuda"), F.one_hot(classes, len(train_idx))


def optimizer(model: Embedder, proxies: nn.Parameter | None = None) -> torch.optim.AdamW:
    groups = [
        {"params": model.backbone.parameters(), "lr": 5e-4, "weight_decay": 1e-4},
        {"params": model.head.parameters(), "lr": 1.6e-3, "weight_decay": 1e-4},
    ]
    if proxies is not None:
        groups.append({"params": [proxies], "lr": 0.012, "weight_decay": 0.0})
    return torch.optim.AdamW(groups)


def train(
    teacher_arch: str,
    teacher_tag: str,
    student_arch: str,
    student_tag: str,
    epochs: int,
    batch_size: int,
    seed: int,
    pretrained_backbone: Path | None,
) -> None:
    from sve_scan.rec_train import Embedder, augment, log, to_input, train_idx

    work = paths.work()
    gallery.current(work)
    images = np.load(work / "gallery.npy", mmap_mode="r")
    per_epoch = len(train_idx) // batch_size
    if not per_epoch:
        raise SystemExit("batch is larger than the training gallery")

    teacher = Embedder(teacher_arch, pretrained=False, normalize_fp32=True)
    teacher.load_state_dict(torch.load(work / f"model_{teacher_tag}.pt", map_location="cpu", weights_only=True))
    teacher.to("cuda", memory_format=torch.channels_last).eval().requires_grad_(False)
    own = Embedder(student_arch, pretrained=pretrained_backbone is None, normalize_fp32=True)
    if pretrained_backbone is not None:
        own.backbone.load_state_dict(torch.load(pretrained_backbone, map_location="cpu", weights_only=True))
    own.to("cuda", memory_format=torch.channels_last)
    centres = initialize_projection(teacher, own, images)
    aligned = Embedder(student_arch, pretrained=False, normalize_fp32=True)
    aligned.to("cuda", memory_format=torch.channels_last).load_state_dict(own.state_dict())
    own.train()
    aligned.train()
    proxies = nn.Parameter(centres.clone())
    states = ((own, optimizer(own, proxies), proxies), (aligned, optimizer(aligned), None))
    base_lrs = [[group["lr"] for group in opt.param_groups] for _, opt, _ in states]

    steps = epochs * per_epoch
    losses = torch.zeros(2, device="cuda")
    window = 0
    start = time.monotonic()
    log(f"gallery {len(images)} train {len(train_idx)} batch {batch_size} epochs {epochs} steps {steps} seed {seed}")
    for epoch in range(epochs):
        order = np.random.default_rng(seed + epoch).permutation(train_idx)
        for offset in range(per_epoch):
            step = epoch * per_epoch + offset
            ids = order[offset * batch_size : (offset + 1) * batch_size]
            with torch.no_grad():
                x = to_input(augment(card_batch(images[ids])))
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    teacher_embedding = torch.cat([teacher(chunk) for chunk in x.split(16)])
                teacher_probs = (17 * (teacher_embedding @ centres.T)).softmax(1)
            targets, onehot = soft_targets(ids)
            warmup = min(1.0, (step + 1) / 450)
            cosine = 0.075 + 0.925 * 0.5 * (1 + math.cos(math.pi * step / steps))
            for i, ((model, opt, learned_proxies), rates) in enumerate(zip(states, base_lrs, strict=True)):
                for group, rate in zip(opt.param_groups, rates, strict=True):
                    group["lr"] = rate * warmup * cosine
                opt.zero_grad(set_to_none=True)
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    embedding = model(x)
                anchors = centres if learned_proxies is None else F.normalize(learned_proxies, dim=1)
                scores = embedding @ anchors.T
                cosface = -(targets * F.log_softmax(30 * (scores - 0.2 * onehot), dim=1)).sum(1).mean()
                kl = F.kl_div(F.log_softmax(scores * 17, dim=1), teacher_probs, reduction="batchmean")
                if learned_proxies is None:
                    agreement = (embedding * teacher_embedding).sum(1).mean()
                    loss = 0.35 * cosface + 0.7 * kl + 5 * (1 - agreement)
                else:
                    loss = 0.7 * cosface + 0.5 * kl
                loss.backward()
                opt.step()
                losses[i] += loss.detach()
            window += 1
            if (step + 1) % 120 == 0 or step + 1 == steps:
                own_loss, aligned_loss = (losses / window).tolist()
                log(
                    f"step {step + 1}/{steps} own {own_loss:.4f} aligned {aligned_loss:.4f} "
                    f"{time.monotonic() - start:.1f}s CUDA {torch.cuda.max_memory_allocated() / 2**20:.0f} MiB"
                )
                losses.zero_()
                window = 0

    for tag, model in ((f"{student_tag}-own", own), (student_tag, aligned)):
        checkpoint = work / f"model_{tag}.pt"
        temp = checkpoint.with_suffix(".pt.tmp")
        torch.save(model.state_dict(), temp)
        temp.replace(checkpoint)
        log(f"saved {checkpoint}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("teacher_arch")
    parser.add_argument("teacher_tag")
    parser.add_argument("student_arch")
    parser.add_argument("student_tag", help="checkpoint tag for the aligned model; the control adds -own")
    parser.add_argument("--epochs", type=int, default=32)
    parser.add_argument("--batch", type=int, default=32)
    parser.add_argument("--seed", type=int, default=120611)
    parser.add_argument("--pretrained-backbone", type=Path, help="local ImageNet backbone state dict")
    parser.add_argument("--cuda-memory-mib", type=int, help="limit the PyTorch CUDA allocator")
    args = parser.parse_args()
    if args.epochs < 1 or args.batch < 2:
        parser.error("epochs must be positive and batch must be at least 2")
    if args.teacher_tag in (args.student_tag, f"{args.student_tag}-own"):
        parser.error("the student tags must differ from the teacher tag")

    if not torch.cuda.is_available():
        parser.exit(1, "rec-distill requires CUDA\n")
    if args.cuda_memory_mib is not None:
        total = torch.cuda.get_device_properties(0).total_memory
        fraction = args.cuda_memory_mib * 2**20 / total
        if not 0 < fraction <= 1:
            parser.error("cuda-memory-mib must be within the device capacity")
        torch.cuda.set_per_process_memory_fraction(fraction)
    torch.set_num_threads(1)
    cv2.setNumThreads(1)
    torch.manual_seed(args.seed)
    np.random.seed(args.seed)
    torch.backends.cudnn.benchmark = False
    torch.set_float32_matmul_precision("high")
    train(
        args.teacher_arch,
        args.teacher_tag,
        args.student_arch,
        args.student_tag,
        args.epochs,
        args.batch,
        args.seed,
        args.pretrained_backbone,
    )


if __name__ == "__main__":
    main()
