const std = @import("std");
const geo = @import("geometry.zig");
const zap = @import("zap");

pub fn main() !void {
    const a = geo.Point{ .x = 1, .y = 2 };
    const b = a.add(geo.Point.origin);
    std.debug.print("{d} {s}\n", .{ b.x, geo.Color.red.name() });
    zap.start(scale(b.x, 2));
}

fn scale(v: i32, k: i32) i32 {
    return v * k;
}
