-- What the MySQL side of the real-database tests reads.
CREATE TABLE customers (id int PRIMARY KEY, name varchar(64) NOT NULL);
CREATE TABLE orders (
  id int PRIMARY KEY,
  customer_id int,
  status varchar(16) NOT NULL DEFAULT 'open',
  amount decimal(12,2),
  note text,
  CONSTRAINT orders_customer FOREIGN KEY (customer_id) REFERENCES customers(id)
);
CREATE VIEW open_orders AS SELECT * FROM orders WHERE status = 'open';
INSERT INTO customers VALUES (1, 'ACME'), (2, '日本語');
INSERT INTO orders VALUES
  (1, 1, 'open', 42.00, 'first'),
  (2, 2, 'paid', 1.50, NULL),
  (3, 1, 'void', 0.01, ''),
  (4, 1, 'open', 9999999999.99, 'big');

CREATE TABLE types (
  id int PRIMARY KEY,
  a_tinyint tinyint,
  a_bool tinyint(1),
  a_smallint smallint,
  a_mediumint mediumint,
  a_int int,
  a_bigint bigint,
  a_uint bigint unsigned,
  a_float float,
  a_double double,
  a_decimal decimal(40,9),
  a_varchar varchar(32),
  a_char char(4),
  a_text text,
  a_json json,
  a_enum enum('open','paid','void'),
  a_set set('a','b'),
  a_date date,
  a_time time(6),
  a_datetime datetime(6),
  a_timestamp timestamp NULL,
  a_blob blob,
  a_binary binary(3),
  a_bit bit(16),
  a_year year
);
INSERT INTO types VALUES (
  1, -1, 1, -2, -3, -4, -9223372036854775808, 18446744073709551615,
  0.1, 0.1, '12345678901234567890.123456789',
  '日本語', 'ab', '', '{"a": 1}', 'open', 'a,b',
  '2026-09-21', '12:00:00.5', '2026-09-21 12:34:56.75', '2026-09-21 12:34:56',
  UNHEX('000102'), UNHEX('000102'), b'0000000100000000', 2026
);
INSERT INTO types (id) VALUES (2);

-- What is text is told by the collation: every one of these but `raw` is text,
-- and MySQL says BINARY of each `_bin` column. `level` is a TINYINT(1) that is
-- no boolean.
CREATE TABLE spellings (
  id int PRIMARY KEY,
  a_varchar_bin varchar(16) COLLATE utf8mb4_bin,
  a_char_bin char(4) CHARACTER SET ascii COLLATE ascii_bin,
  a_enum_bin enum('open','paid') COLLATE utf8mb4_bin,
  a_tinytext tinytext COLLATE utf8mb4_bin,
  a_mediumtext mediumtext,
  a_longtext longtext COLLATE utf8mb4_bin,
  a_json json,
  raw varbinary(8),
  level tinyint(1) unsigned
);
INSERT INTO spellings VALUES
  (1, 'abc', 'ab', 'paid', 'tiny', 'medium', 'long', '{"a": "hello"}', 'abc', 200);

-- Midnight, whose time the protocol leaves out, and the dates that are zero.
CREATE TABLE times (
  id int PRIMARY KEY,
  a_date date NOT NULL,
  a_datetime datetime NOT NULL,
  a_fine_datetime datetime(6) NOT NULL,
  a_timestamp timestamp NOT NULL
);
SET SESSION sql_mode = '';
INSERT INTO times VALUES
  (1, '2024-01-01', '2024-01-01', '2024-01-01', '2024-01-01 00:00:00'),
  (2, '0000-00-00', '0000-00-00', '0000-00-00', '0000-00-00 00:00:00'),
  (3, '2024-00-00', '2024-01-01 12:00:00', '2024-01-01 12:00:00.5', '2024-01-01 12:00:00');
SET SESSION sql_mode = DEFAULT;

-- A key of two columns, which `x` is part of beside a reference of its own.
CREATE TABLE pairs (a int, b int, PRIMARY KEY (a, b));
CREATE TABLE pair_users (
  x int,
  y int,
  CONSTRAINT to_customer FOREIGN KEY (x) REFERENCES customers(id),
  CONSTRAINT to_pair FOREIGN KEY (x, y) REFERENCES pairs(a, b)
);

-- A user who may only read, and a table named like one of `app`.
CREATE USER kurama_reader@'%' IDENTIFIED BY 'fake-client-secret';
GRANT SELECT ON app.* TO kurama_reader@'%';
CREATE DATABASE warehouse;
CREATE TABLE warehouse.orders (id int PRIMARY KEY, shelf varchar(8));
CREATE TABLE warehouse.shelves (
  id int PRIMARY KEY,
  placed int,
  FOREIGN KEY (placed) REFERENCES warehouse.orders(id)
);
GRANT SELECT ON warehouse.* TO kurama@'%', kurama_reader@'%';

-- It answers with two results and changes a row. MySQL takes no CREATE
-- PROCEDURE from a prepared statement, so no test can make it.
DELIMITER //
CREATE PROCEDURE answer_twice()
BEGIN
  SELECT 1 AS one;
  SELECT 2 AS two, 3 AS three;
  UPDATE orders SET status = 'called' WHERE id = 1;
END //
DELIMITER ;
