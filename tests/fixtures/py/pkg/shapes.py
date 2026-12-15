from dataclasses import dataclass, field

from . import models
from .models import User


@dataclass(frozen=True)
class Box:
    """A box."""

    width: int
    height: int = 1
    tags: list[str] = field(default_factory=list)
    KIND = "box"

    @property
    def area(self) -> int:
        return self.width * self.height

    async def owner(self) -> User:
        def pick():
            return models.User("x")

        return pick()


class Plain:
    def __init__(self, size):
        self.size = size
        self._cache = None
