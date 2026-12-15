#include "shape.h"

namespace geo {

Shape::Shape(std::string name) : name_(std::move(name)) {}

Circle::Circle(double r) : Shape("circle"), r_(r) {}

// Pi r squared.
double Circle::area() const {
    return 3.14159 * square(r_);
}

Circle Circle::unit() {
    return Circle(1.0);
}

}  // namespace geo
