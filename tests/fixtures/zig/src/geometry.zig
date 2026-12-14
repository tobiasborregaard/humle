const std = @import("std");

/// A point on the plane.
pub const Point = struct {
    x: i32,
    y: i32 = 0,

    pub const origin = Point{ .x = 0 };

    /// Adds two points.
    pub fn add(self: Point, other: Point) Point {
        return .{ .x = self.x + other.x, .y = self.y + other.y };
    }

    fn norm(self: *const Point) i32 {
        return self.x * self.x + self.y * self.y;
    }
};

pub const Shape = union(enum) {
    circle: u32,
    square: u32,
};

pub const Color = enum(u8) {
    red,
    green,
    blue,

    pub fn name(c: Color) []const u8 {
        return @tagName(c);
    }
};

pub const GeoError = error{ OutOfBounds, Degenerate };

pub fn List(comptime T: type) type {
    return struct {
        items: []T,

        const Self = @This();

        pub fn len(self: Self) usize {
            return self.items.len;
        }
    };
}

pub var counter: u32 = 0;
const max_points = 64;

test "add points" {
    const p = Point.add(.{ .x = 1 }, .{ .x = 2 });
    try std.testing.expect(p.x == 3);
}
