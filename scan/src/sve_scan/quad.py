"""Rectify or crop a detected card for the recogniser."""

import cv2
import numpy as np

W, H = 240, 336
CARD_RATIO = 459 / 641  # short/long


def order(pts: np.ndarray) -> np.ndarray:
    """TL, TR, BR, BL."""
    pts = pts.reshape(4, 2).astype(np.float32)
    c = pts.mean(0)
    ang = np.arctan2(pts[:, 1] - c[1], pts[:, 0] - c[0])
    pts = pts[np.argsort(ang)]  # clockwise from -pi (left/top-left side)
    # rotate so first is the one with smallest x+y
    k = int(np.argmin(pts.sum(1)))
    return np.roll(pts, -k, axis=0)


def rectify(img: np.ndarray, quad: np.ndarray) -> np.ndarray:
    q = order(quad)
    e = np.linalg.norm(np.roll(q, -1, 0) - q, axis=1)
    if (e[0] + e[2]) > (e[1] + e[3]):  # landscape → make long side vertical
        q = np.roll(q, -1, axis=0)
    dst = np.float32([[0, 0], [W, 0], [W, H], [0, H]])
    m = cv2.getPerspectiveTransform(q.astype(np.float32), dst)
    return cv2.warpPerspective(img, m, (W, H), flags=cv2.INTER_AREA)


def squash(img: np.ndarray) -> np.ndarray:
    return cv2.resize(img, (W, H), interpolation=cv2.INTER_AREA)


def center_crop(img: np.ndarray, frac: float = 0.8) -> np.ndarray:
    h, w = img.shape[:2]
    ch = min(h * frac, w * frac / CARD_RATIO)
    cw = ch * CARD_RATIO
    y0, x0 = int((h - ch) / 2), int((w - cw) / 2)
    return squash(img[y0 : y0 + int(ch), x0 : x0 + int(cw)])
