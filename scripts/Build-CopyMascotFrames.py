"""Prepare Wumo's 4-by-3 GPT Image storyboard for oil-motion's transparent atlas packer."""

import argparse
from collections.abc import Iterator
from math import atan2, ceil, cos, degrees, exp, sin, tau
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter


FRAME_SIZE = (108, 126)
FPS = 60
SUPERSAMPLE = 2
SPRITE_PADDING = 8 * SUPERSAMPLE
# Hold lengths from the silk drop through the catch, blink and retract.
POSE_TIMING = (4, 3, 3, 3, 3, 2, 2, 2, 3, 3, 3, 5)
GROUND_TIMING = (4, 3, 2, 2, 2, 2, 2, 2, 3, 2, 2, 2)
LEG_CENTERS = (0.13, 0.32, 0.68, 0.87)


def read_poses(path: Path) -> list[Image.Image]:
    with Image.open(path) as source:
        if "A" not in source.getbands():
            raise ValueError("The storyboard must have a transparent alpha channel")
        sheet = source.convert("RGBA")

    poses = []
    for index in range(len(POSE_TIMING)):
        row, column = divmod(index, 4)
        cell = sheet.crop((
            round(column * sheet.width / 4),
            round(row * sheet.height / 3),
            round((column + 1) * sheet.width / 4),
            round((row + 1) * sheet.height / 3),
        ))
        alpha = cell.getchannel("A")
        # Retain soft ink edges while clearing isolated, low-alpha pixels in the gutters.
        ink = alpha.point(lambda value: 255 if value >= 128 else 0)
        cell.putalpha(ImageChops.multiply(alpha, ink.filter(ImageFilter.MaxFilter(7))))
        bounds = cell.getbbox()
        if bounds is None:
            raise ValueError(f"Storyboard pose {index + 1} is empty")
        poses.append(cell.crop(bounds))
    return poses


def ease(progress: float) -> float:
    progress = max(0, min(progress, 1))
    return progress * progress * (3 - 2 * progress)


def vertical_position(milliseconds: float) -> float:
    drop = min(milliseconds / 220, 1)
    return -38 + 75 * (1 - (1 - drop) ** 3) - 25 * ease((milliseconds - 340) / 240)


def sway(milliseconds: float) -> float:
    # The first swing carries the momentum from the drop, then the silk settles on the way up.
    envelope = ease((milliseconds - 44) / 68) * (1 - ease((milliseconds - 435) / 145))
    decay = exp(-max(milliseconds - 135, 0) / 235)
    return 9 * envelope * decay * sin(tau * (milliseconds - 55) / 310)


def flex_legs(sprite: Image.Image, milliseconds: float) -> Image.Image:
    """Flex the four free legs at different phases, keeping the head and the grasp fixed."""
    strength = ease(milliseconds / 62) * (1 - ease((milliseconds - 410) / 170))
    if strength == 0:
        return sprite

    phase = tau * (milliseconds - 70) / 250
    offsets = []
    for index, center in enumerate(LEG_CENTERS):
        direction = -1 if center < 0.5 else 1
        leg_phase = phase - (0.65 * index)
        across = direction * 4.4 * sin(leg_phase)
        vertical = 6.2 * cos(leg_phase - 0.4)
        offsets.append((center, across * strength * SUPERSAMPLE, vertical * strength * SUPERSAMPLE))

    width = sprite.width - 2 * SPRITE_PADDING
    height = sprite.height - 2 * SPRITE_PADDING
    joint_start, joint_end = 0.04, 0.43

    def source_point(x: int, y: int) -> tuple[float, float]:
        relative_x = (x - SPRITE_PADDING) / width
        relative_y = (y - SPRITE_PADDING) / height
        # A smooth falloff bends the tips while leaving each leg rooted in the body.
        joint = 1 - ease((relative_y - joint_start) / (joint_end - joint_start))
        for center, across, vertical in offsets:
            weight = joint * (1 - ease(abs(relative_x - center) / 0.19))
            x -= across * weight
            y -= vertical * weight
        return x, y

    mesh = []
    cell = 8 * SUPERSAMPLE
    warped_height = min(sprite.height, cell * ceil((SPRITE_PADDING + height * joint_end) / cell))
    for top in range(0, warped_height, cell):
        bottom = min(top + cell, warped_height)
        for left in range(0, sprite.width, cell):
            right = min(left + cell, sprite.width)
            quad = (source_point(left, top) + source_point(left, bottom)
                    + source_point(right, bottom) + source_point(right, top))
            mesh.append(((left, top, right, bottom), quad))
    legs = sprite.transform((sprite.width, warped_height), Image.Transform.MESH, mesh, Image.Resampling.BICUBIC)
    result = sprite.copy()
    result.paste(legs, (0, 0))
    return result


def web_frames(poses: list[Image.Image]) -> Iterator[Image.Image]:
    scale = SUPERSAMPLE * min(98 / max(pose.width for pose in poses), 84 / max(pose.height for pose in poses))
    canvas_size = tuple(size * SUPERSAMPLE for size in FRAME_SIZE)
    silk_anchor = canvas_size[0] // 2
    index = 0
    for pose, copies in zip(poses, POSE_TIMING, strict=True):
        art = pose.resize((round(pose.width * scale), round(pose.height * scale)), Image.Resampling.LANCZOS)
        alpha = art.getchannel("A")
        # Locate the silk by the upper body, since the incoming file makes the full silhouette asymmetric.
        core = alpha.crop((0, 0, art.width, art.height // 2)).getbbox()
        center = (core[0] + core[2]) // 2
        attachment = next(y for y in range(art.height) if alpha.getpixel((center, y)) >= 128)
        sprite = Image.new("RGBA", (art.width + 2 * SPRITE_PADDING, art.height + 2 * SPRITE_PADDING))
        sprite.alpha_composite(art, (SPRITE_PADDING, SPRITE_PADDING))
        pivot = (center + SPRITE_PADDING, attachment + SPRITE_PADDING)

        for _ in range(copies):
            milliseconds = index * 1000 / FPS
            offset = sway(milliseconds) * SUPERSAMPLE
            top = round(vertical_position(milliseconds) * SUPERSAMPLE)
            tip_x = round(silk_anchor + offset)
            tip_y = top + attachment
            tilt = degrees(atan2(offset, max(tip_y, 28 * SUPERSAMPLE))) * 0.85
            pose_frame = flex_legs(sprite, milliseconds).rotate(
                tilt, Image.Resampling.BICUBIC, center=pivot,
            )
            frame = Image.new("RGBA", canvas_size)
            if tip_y > 0:
                ImageDraw.Draw(frame).line(
                    (silk_anchor, 0, tip_x, tip_y + 2 * SUPERSAMPLE),
                    fill=(207, 220, 226, 200),
                    width=3,
                )
            frame.alpha_composite(pose_frame, (tip_x - pivot[0], top - SPRITE_PADDING))
            yield frame.resize(FRAME_SIZE, Image.Resampling.LANCZOS)
            index += 1


def ground_frames(poses: list[Image.Image]) -> Iterator[Image.Image]:
    # Keep the feet on a shared baseline while the file enters from the right.
    scale = min(96 / max(pose.width for pose in poses), 84 / max(pose.height for pose in poses))
    baseline = (FRAME_SIZE[1] + round(max(pose.height for pose in poses) * scale)) // 2
    for pose, copies in zip(poses, GROUND_TIMING, strict=True):
        art = pose.resize((round(pose.width * scale), round(pose.height * scale)), Image.Resampling.LANCZOS)
        frame = Image.new("RGBA", FRAME_SIZE)
        frame.alpha_composite(art, (6, baseline - art.height))
        for _ in range(copies):
            yield frame


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("storyboard", type=Path)
    parser.add_argument("frames", type=Path)
    parser.add_argument("--ground", action="store_true", help="Render the standing file catch")
    args = parser.parse_args()
    args.frames.mkdir(parents=True, exist_ok=True)
    if any(args.frames.glob("frame_*.png")):
        parser.error("Use an empty frame directory when rebuilding the atlas")
    poses = read_poses(args.storyboard)
    frames = ground_frames(poses) if args.ground else web_frames(poses)
    for index, frame in enumerate(frames):
        frame.save(args.frames / f"frame_{index:02}.png")
