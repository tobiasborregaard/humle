# frozen_string_literal: true

module Shop
  # A priced line item.
  Item = Struct.new(:name, :price) do
    def to_s
      "#{name}: #{price}"
    end
  end
end
