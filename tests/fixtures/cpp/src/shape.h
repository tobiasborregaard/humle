#pragma once
#include <string>

namespace geo {

/// Something with an area.
class Shape {
public:
    explicit Shape(std::string name);
    virtual ~Shape() = default;
    virtual double area() const = 0;
    const std::string &name() const { return name_; }

protected:
    std::string name_;
};

class Circle : public Shape {
public:
    Circle(double r);
    double area() const override;
    static Circle unit();

private:
    double r_;
};

template <typename T>
T square(T x) {
    return x * x;
}

}  // namespace geo
