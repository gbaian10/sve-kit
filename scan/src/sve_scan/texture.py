"""Separate smooth lighting and surface texture from aligned BGR card photos."""

import cv2
import numpy as np


def texture_layers(photo, art, valid):
    """Fit local gain and offset before extracting glare from the residual."""
    # Match the photo's blur so the printed artwork does not leak into the texture.
    laplacian = cv2.Laplacian(photo, cv2.CV_32F)
    best = None
    for sigma in (0.0, 0.8, 1.4, 2.2, 3.2):
        blurred = cv2.GaussianBlur(art, (0, 0), sigma) if sigma else art
        error = float(np.mean((cv2.Laplacian(blurred, cv2.CV_32F) - laplacian)[valid] ** 2))
        if best is None or error < best[0]:
            best = (error, blurred)
    matched = best[1]

    def box(x):
        return cv2.blur(x, (31, 31))

    weights = valid.astype(np.float32)
    mask = weights[..., None]
    count = np.maximum(box(weights), 1e-3)[..., None]
    mean_art, mean_photo = box(matched * mask) / count, box(photo * mask) / count
    cov = box(matched * photo * mask) / count - mean_art * mean_photo
    var = box(matched * matched * mask) / count - mean_art * mean_art
    gain = cov / (var + 0.01)
    offset = mean_photo - gain * mean_art
    gain, offset = box(gain), box(offset)
    residual = np.clip(photo - (gain * matched + offset), -0.3, 0.3)
    # Misalignment near printed text leaves edges that are not surface texture.
    gray = cv2.cvtColor(matched, cv2.COLOR_BGR2GRAY)
    edges = np.hypot(cv2.Sobel(gray, cv2.CV_32F, 1, 0), cv2.Sobel(gray, cv2.CV_32F, 0, 1))
    residual[cv2.dilate((edges > 0.25).astype(np.uint8), np.ones((3, 3), np.uint8)).astype(bool)] = 0
    return tuple(
        np.where(valid[..., None], layer, default) for layer, default in ((gain, 1.0), (offset, 0.0), (residual, 0.0))
    )
